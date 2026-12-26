mod support;

use nixsmith_cache::NarInfo;
use nixsmith_store::{AddPathError, AddedBy, Ending};
use reqwest::{RequestBuilder, StatusCode};
use sqlx::PgPool;
use support::pod::Pod;
use support::{LIBRARY, PROGRAM, SYSTEM, Server, nar_info_of, new_path};

/// What Nix calls a source file with the text "example".
const SOURCE: &str = "a6kh8214xw49581vsiafpjrb3q76w0i3-example.txt";
const SOURCE_ADDRESS: &str = "fixed:r:sha256:0g5zlrilklcqa8vajq0sii9vbmniinyfgwfbyg07mhrqn1fifmqy";
const SOURCE_NAR: &[u8] = b"\x0d\0\0\0\0\0\0\0nix-archive-1\0\0\0\x01\0\0\0\0\0\0\0(\0\0\0\0\0\0\0\
    \x04\0\0\0\0\0\0\0type\0\0\0\0\x07\0\0\0\0\0\0\0regular\0\x08\0\0\0\0\0\0\0contents\
    \x08\0\0\0\0\0\0\0example\n\x01\0\0\0\0\0\0\0)\0\0\0\0\0\0\0";

const ADDED: StatusCode = StatusCode::NO_CONTENT;

#[sqlx::test(migrations = false)]
async fn a_trusted_builder_adds_to_its_own_cache(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::builder(&server, "private", None, PROGRAM).await;
    assert_eq!(pod.add(PROGRAM, b"program", &[]).await, ADDED);
    let path = format!("private/{}", nar_info_of(PROGRAM));
    let response = server.get(&path).bearer_auth("read").send().await.unwrap();
    let nar_info: NarInfo = response.text().await.unwrap().parse().unwrap();
    let key = server.key.public();
    assert!(key.verifies(&nar_info.info, &nar_info.signatures[0]));
    let other = format!("public/{}", nar_info_of(PROGRAM));
    assert_eq!(server.status(&other).await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_builder_cannot_upload_outside_its_step(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::builder(&server, "public", None, PROGRAM).await;
    // Another pod does build this one.
    Pod::builder(&server, "public", None, LIBRARY).await;
    let refused = StatusCode::FORBIDDEN;
    assert_eq!(pod.add(LIBRARY, b"library", &[]).await, refused);

    let mut source = new_path(&pod.upload(SOURCE_NAR).await, &[]);
    source.ca = Some(SOURCE_ADDRESS.into());
    assert_eq!(pod.publish(SOURCE, &source).await.status(), refused);
    assert!(!pod.sees(LIBRARY).await && !pod.sees(SOURCE).await);
}

#[sqlx::test(migrations = false)]
async fn pull_requests_share_nothing(pool: PgPool) {
    let server = Server::start(pool).await;
    let seven = Pod::builder(&server, "public", Some(7), PROGRAM).await;
    let eight = Pod::builder(&server, "public", Some(8), SYSTEM).await;
    let trusted = Pod::builder(&server, "public", None, LIBRARY).await;
    assert_eq!(seven.add(PROGRAM, b"hostile", &[]).await, ADDED);

    assert!(seven.sees(PROGRAM).await);
    assert!(!eight.sees(PROGRAM).await);
    assert!(!trusted.sees(PROGRAM).await);
    let public = format!("public/{}", nar_info_of(PROGRAM));
    assert_eq!(server.status(&public).await, StatusCode::NOT_FOUND);

    // Knowing the file's address does not help either.
    let (nar_info, url) = seven.nar_info(PROGRAM).await;
    let status = |request: RequestBuilder| async { request.send().await.unwrap().status() };
    assert_eq!(status(seven.get(&url)).await, StatusCode::OK);
    assert_eq!(status(eight.get(&url)).await, StatusCode::NOT_FOUND);
    // Nor can another pull request build on it.
    assert_eq!(
        eight.add(SYSTEM, b"system", &[PROGRAM]).await,
        StatusCode::CONFLICT
    );

    let signature = &nar_info.signatures[0];
    let key = server.untrusted_key.public();
    assert!(key.verifies(&nar_info.info, signature));
    assert!(!server.key.public().verifies(&nar_info.info, signature));
}

#[sqlx::test(migrations = false)]
async fn an_untrusted_pod_reads_trusted_results_only_from_a_public_cache(pool: PgPool) {
    let server = Server::start(pool).await;
    // In this order, because the public cache is an upstream of the private one.
    for (cache, is_visible) in [("private", false), ("public", true)] {
        let trusted = Pod::builder(&server, cache, None, SYSTEM).await;
        assert_eq!(trusted.add(SYSTEM, cache.as_bytes(), &[]).await, ADDED);
        let (_, url) = trusted.nar_info(SYSTEM).await;

        let untrusted = Pod::builder(&server, cache, Some(7), PROGRAM).await;
        assert_eq!(untrusted.sees(SYSTEM).await, is_visible);
        let file = untrusted.get(&url).send().await.unwrap().status();
        assert_eq!(file == StatusCode::OK, is_visible);
        let status = untrusted.add(PROGRAM, b"program", &[SYSTEM]).await;
        assert_eq!(status == ADDED, is_visible);
    }
}

#[sqlx::test(migrations = false)]
async fn a_token_is_only_good_for_its_own_attempt(pool: PgPool) {
    let server = Server::start(pool).await;
    let mut pod = Pod::builder(&server, "public", None, PROGRAM).await;

    // It cannot name a cache itself, not even its own.
    for cache in ["public", "private"] {
        let url = format!("{}/{cache}/upload/nar", server.url);
        let request = server.http.put(url).bearer_auth(&pod.token);
        let status = request.send().await.unwrap().status();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let private = server.get("private/nix-cache-info");
    let status = private.bearer_auth(&pod.token).send().await.unwrap();
    assert_eq!(status.status(), StatusCode::UNAUTHORIZED);

    let database = &server.database;
    let info = || async { pod.get("nix-cache-info").send().await.unwrap().status() };
    assert_eq!(info().await, StatusCode::OK);
    database
        .end_attempt(pod.attempt, Ending::Lost, None)
        .await
        .unwrap();
    assert_eq!(info().await, StatusCode::UNAUTHORIZED);
    for token in ["push", "read", ""] {
        pod.token = token.into();
        let status = pod.get("nix-cache-info").send().await.unwrap().status();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test(migrations = false)]
async fn an_attempt_that_ends_during_a_request_adds_nothing(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::builder(&server, "public", None, PROGRAM).await;
    let new = new_path(&pod.upload(b"program").await, &[]);
    let database = &server.database;
    let attempt = database.find_attempt(&pod.token).await.unwrap().unwrap();
    // The request got this far with a valid token.
    let ended = database.end_attempt(pod.attempt, Ending::Lost, None);
    ended.await.unwrap();
    let (path, added_by) = (PROGRAM.parse().unwrap(), AddedBy::Attempt(pod.attempt));
    let added = database.add_path(attempt.scope, &path, &new, &added_by);
    assert!(matches!(added.await, Err(AddPathError::AttemptEnded)));
    let public = format!("public/{}", nar_info_of(PROGRAM));
    assert_eq!(server.status(&public).await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn an_evaluator_uploads_only_what_follows_from_its_contents(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "public", Some(7)).await;
    let mut source = new_path(&pod.upload(SOURCE_NAR).await, &[]);
    let refused = StatusCode::FORBIDDEN;
    assert_eq!(pod.publish(SOURCE, &source).await.status(), refused);

    source.ca = Some(SOURCE_ADDRESS.into());
    assert_eq!(pod.publish(PROGRAM, &source).await.status(), refused);
    let mut other = new_path(&pod.upload(b"something else").await, &[]);
    other.ca = source.ca.clone();
    assert_eq!(pod.publish(SOURCE, &other).await.status(), refused);

    assert_eq!(pod.publish(SOURCE, &source).await.status(), ADDED);
    assert!(pod.sees(SOURCE).await);
}
