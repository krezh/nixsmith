mod support;

use nixsmith_core::views::{CacheDetails, StartPush, StartedPush};
use reqwest::{Method, Response, StatusCode};
use sqlx::{PgPool, query, query_as, query_scalar};
use support::site::{ALEX, Site, VISITOR};
use support::{LIBRARY, PROGRAM, SYSTEM, compress, new_path};

const PUSH: &str = "push";

async fn start(
    site: &Site,
    token: Option<&str>,
    cache: &str,
    name: Option<&str>,
    roots: &[&str],
    paths: &[&str],
) -> Response {
    let read = |paths: &[&str]| paths.iter().map(|path| path.parse().unwrap()).collect();
    let push = StartPush {
        name: name.map(|name| name.parse().unwrap()),
        roots: read(roots),
        paths: read(paths),
    };
    let request = site.request(Method::POST, &format!("caches/{cache}/pushes"), token);
    let request = request.header("content-type", "application/json");
    let request = request.body(serde_json::to_vec(&push).unwrap());
    request.send().await.unwrap()
}

/// Returns the id of the push, and what is missing.
async fn started(
    site: &Site,
    name: Option<&str>,
    root: &str,
    paths: &[&str],
) -> (i64, Vec<String>) {
    let response = start(site, Some(ALEX), "public", name, &[root], paths).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.bytes().await.unwrap();
    let StartedPush { id, missing } = serde_json::from_slice(&body).unwrap();
    let mut missing: Vec<String> = missing.iter().map(ToString::to_string).collect();
    missing.sort();
    (id, missing)
}

async fn complete(site: &Site, cache: &str, id: i64) -> StatusCode {
    let address = format!("caches/{cache}/pushes/{id}/complete");
    let request = site.request(Method::POST, &address, Some(ALEX));
    request.send().await.unwrap().status()
}

async fn forget(site: &Site, token: &str, name: &str) -> StatusCode {
    let address = format!("caches/public/names/{name}");
    let request = site.request(Method::DELETE, &address, Some(token));
    request.send().await.unwrap().status()
}

/// What clean-up has to keep, with the id of its push.
async fn roots(site: &Site) -> Vec<(i64, String)> {
    query_as("SELECT push_id, path::text FROM roots ORDER BY push_id")
        .fetch_all(&site.server.pool)
        .await
        .unwrap()
}

async fn pushed(site: &Site) -> Vec<(String, String)> {
    let caches: Vec<CacheDetails> = site.read("caches", None).await;
    let public = caches.into_iter().find(|cache| cache.name == "public");
    let pushed = public.unwrap().pushed.into_iter();
    pushed.map(|push| (push.name, push.pushed_by)).collect()
}

#[sqlx::test(migrations = false)]
async fn a_name_moves_on_once_the_whole_push_has_arrived(pool: PgPool) {
    let site = Site::new(pool).await;
    let paths = [LIBRARY, PROGRAM];
    let (first, missing) = started(&site, Some("mars"), PROGRAM, &paths).await;
    assert_eq!(missing, paths);
    site.server.add("public", LIBRARY, &[]).await;
    assert_eq!(complete(&site, "public", first).await, StatusCode::CONFLICT);
    assert_eq!(pushed(&site).await, []);
    site.server.add("public", PROGRAM, &[LIBRARY]).await;
    let done = complete(&site, "public", first).await;
    assert_eq!(done, StatusCode::NO_CONTENT);
    let by_alex = ("mars".to_owned(), "Alex".to_owned());
    assert_eq!(pushed(&site).await, [by_alex]);

    // Until the next one is complete, both are kept.
    let paths = [LIBRARY, PROGRAM, SYSTEM];
    let (second, missing) = started(&site, Some("mars"), SYSTEM, &paths).await;
    assert_eq!(missing, [SYSTEM]);
    let both = [(first, PROGRAM.to_owned()), (second, SYSTEM.to_owned())];
    assert_eq!(roots(&site).await, both);
    site.server.add("public", SYSTEM, &[PROGRAM]).await;
    complete(&site, "public", second).await;
    assert_eq!(roots(&site).await, both[1..]);

    // Repeating the first one changes nothing.
    let again = complete(&site, "public", first).await;
    assert_eq!(again, StatusCode::NO_CONTENT);
    assert_eq!(roots(&site).await, both[1..]);
}

#[sqlx::test(migrations = false)]
async fn without_a_name_nothing_is_kept_for_ever(pool: PgPool) {
    let site = Site::new(pool).await;
    site.server.add("public", LIBRARY, &[]).await;
    query("UPDATE objects SET last_needed_at = now() - interval '90 days'")
        .execute(&site.server.pool)
        .await
        .unwrap();
    let (id, missing) = started(&site, None, LIBRARY, &[LIBRARY]).await;
    assert_eq!((missing.len(), roots(&site).await.len()), (0, 1));
    complete(&site, "public", id).await;
    assert_eq!(roots(&site).await, []);
    let sql = "SELECT last_needed_at > now() - interval '1 minute' FROM objects";
    let is_fresh: bool = query_scalar(sql)
        .fetch_one(&site.server.pool)
        .await
        .unwrap();
    assert!(is_fresh);
}

#[sqlx::test(migrations = false)]
async fn a_name_can_be_forgotten(pool: PgPool) {
    let site = Site::new(pool).await;
    site.server.add("public", LIBRARY, &[]).await;
    for name in ["mars", "team/venus"] {
        let (id, _) = started(&site, Some(name), LIBRARY, &[LIBRARY]).await;
        complete(&site, "public", id).await;
    }
    let visitor = forget(&site, VISITOR, "mars").await;
    assert_eq!(visitor, StatusCode::FORBIDDEN);
    let done = forget(&site, ALEX, "team%2Fvenus").await;
    assert_eq!(done, StatusCode::NO_CONTENT);
    assert_eq!(roots(&site).await.len(), 1);
    assert_eq!(pushed(&site).await.len(), 1);
    // The machine that has the push token may do it too.
    assert_eq!(forget(&site, PUSH, "mars").await, StatusCode::NO_CONTENT);
    for name in ["mars", "never", "not%20a%20name"] {
        assert_eq!(forget(&site, ALEX, name).await, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrations = false)]
async fn only_the_group_and_push_tokens_may_push(pool: PgPool) {
    let site = Site::new(pool).await;
    let upload = format!("{}/public/upload/nar", site.server.url);
    let body = compress(b"contents").await;
    for (token, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some("wrong"), StatusCode::UNAUTHORIZED),
        // The password for reading.
        (Some("read"), StatusCode::UNAUTHORIZED),
        (Some(VISITOR), StatusCode::FORBIDDEN),
        (Some(ALEX), StatusCode::OK),
        (Some(PUSH), StatusCode::OK),
    ] {
        let push = start(&site, token, "public", None, &[LIBRARY], &[LIBRARY]).await;
        assert_eq!(push.status(), status, "{token:?}");
        let mut request = site.server.http.put(&upload).body(body.clone());
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        assert_eq!(request.send().await.unwrap().status(), status, "{token:?}");
    }
    // Another page could make a browser send this.
    let request = site.server.http.put(&upload).body(body);
    let request = request.header("cookie", format!("nixsmith_session={ALEX}"));
    let status = request.send().await.unwrap().status();
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A push token gives access to nothing else.
    assert_eq!(
        site.status("builds", Some(PUSH)).await,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = false)]
async fn each_path_says_who_added_it(pool: PgPool) {
    let site = Site::new(pool).await;
    let uploaded = site.server.upload("public", b"library").await;
    let address = format!("{}/public/upload/paths/{LIBRARY}", site.server.url);
    let request = site.server.http.put(address).bearer_auth(ALEX);
    let request = request.header("content-type", "application/json");
    let new = serde_json::to_vec(&new_path(&uploaded, &[])).unwrap();
    let status = request.body(new).send().await.unwrap().status();
    assert_eq!(status, StatusCode::NO_CONTENT);
    site.server.add("public", PROGRAM, &[]).await;
    let added: Vec<(String, String)> =
        query_as("SELECT added_by_kind, added_by FROM cache_paths ORDER BY path")
            .fetch_all(&site.server.pool)
            .await
            .unwrap();
    let expected = [("user", "Alex"), ("push_token", "ci")];
    assert_eq!(added, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
}

#[sqlx::test(migrations = false)]
async fn an_upstream_cache_counts_and_mistakes_are_refused(pool: PgPool) {
    let site = Site::new(pool).await;
    site.server.add("public", LIBRARY, &[]).await;
    // The public cache is an upstream of the private one.
    let push = start(
        &site,
        Some(ALEX),
        "private",
        Some("x"),
        &[LIBRARY],
        &[LIBRARY],
    )
    .await;
    let push: StartedPush = serde_json::from_slice(&push.bytes().await.unwrap()).unwrap();
    assert_eq!(push.missing, []);
    // It belongs to the other cache.
    let wrong = complete(&site, "public", push.id).await;
    assert_eq!(wrong, StatusCode::NOT_FOUND);
    let done = complete(&site, "private", push.id).await;
    assert_eq!(done, StatusCode::NO_CONTENT);

    for (cache, roots, paths, status) in [
        (
            "other",
            [LIBRARY].as_slice(),
            [LIBRARY],
            StatusCode::NOT_FOUND,
        ),
        ("public", &[], [LIBRARY], StatusCode::BAD_REQUEST),
        ("public", &[PROGRAM], [LIBRARY], StatusCode::BAD_REQUEST),
    ] {
        let push = start(&site, Some(ALEX), cache, None, roots, &paths).await;
        assert_eq!(push.status(), status);
    }
}
