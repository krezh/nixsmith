mod support;

use std::time::Duration;

use async_compression::tokio::bufread::ZstdEncoder;
use async_compression::tokio::write::ZstdDecoder;
use axum::body::Bytes;
use futures::stream;
use nixsmith_core::{
    CacheName, ContentAddressError, DerivationStream, Needed, StepDerivation, StorePath, check_text,
};
use nixsmith_store::Work;
use object_store::ObjectStoreExt;
use object_store::path::Path;
use reqwest::{Body, Response, StatusCode};
use serde_json::{Value, json};
use sqlx::{PgPool, query, query_as, query_scalar};
use support::git_host::{FakeHost, serve_repo, serve_repo_as};
use support::pod::Pod;
use support::{Server, compress};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_util::io::{ReaderStream, StreamReader};
use uuid::Uuid;

const OK: StatusCode = StatusCode::NO_CONTENT;
const SOURCES: [&str; 2] = [
    "29zx5a04c2g1hrzdzb9zzp2iq9sg2gz4-program-source",
    "ig2z9b3kadrgn46izr32br97x62w9dv6-library-source",
];
const LIBRARY: &str = "sh1pn3xf4gjkj33sqrm3lmv29zyc1f6s-library.drv";
const PROGRAM: &str = "9w8z6z107f9n8qn1mqv303gkh805vy31-program.drv";
const LIBRARY_OUT: &str = "b3iklvnq3ki6wqac9gjqg895538mld2m-library";
const PROGRAM_OUT: &str = "rsyjgv9kgbq5fy65cy8nmj2k81yzzkds-program";

struct Drv {
    path: StorePath,
    contents: Vec<u8>,
}

/// A `.drv` file that Nix made from `data/program.nix`.
fn drv(name: &str) -> Drv {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
    Drv {
        path: name.parse().unwrap(),
        contents: std::fs::read(format!("{folder}/{name}")).unwrap(),
    }
}

/// The library with another output path, in a `.drv` file whose own path is right.
fn forged(out: &str) -> Drv {
    let library = drv(LIBRARY);
    let contents = String::from_utf8(library.contents).unwrap();
    let contents = contents.replace(LIBRARY_OUT, out);
    let references = [SOURCES[1].parse().unwrap()];
    match check_text(&library.path, contents.as_bytes(), &references) {
        Err(ContentAddressError::WrongPath(path)) => Drv {
            path: path.parse().unwrap(),
            contents: contents.into(),
        },
        other => panic!("{other:?}"),
    }
}

/// A program that needs a library.
fn graph() -> (Drv, Drv) {
    (drv(LIBRARY), drv(PROGRAM))
}

async fn put(pod: &Pod<'_>, derivations: &[&Drv]) -> StatusCode {
    put_to(pod, "derivations", derivations).await
}

async fn put_files(pod: &Pod<'_>, derivations: &[&Drv]) -> StatusCode {
    put_to(pod, "derivations/files", derivations).await
}

async fn put_to(pod: &Pod<'_>, endpoint: &str, derivations: &[&Drv]) -> StatusCode {
    let mut plain = Vec::new();
    for drv in derivations {
        DerivationStream::write(&drv.path, &drv.contents, &mut plain).unwrap();
    }
    let request = pod.server.http.put(pod.url(endpoint));
    let request = request.bearer_auth(&pod.token).body(compress(&plain).await);
    request.send().await.unwrap().status()
}

async fn post(pod: &Pod<'_>, endpoint: &str, body: Value) -> Response {
    let request = pod.server.http.post(pod.url(endpoint));
    let request = request.bearer_auth(&pod.token);
    let request = request.header("content-type", "application/json");
    request.body(body.to_string()).send().await.unwrap()
}

async fn events(pod: &Pod<'_>, first: u64, events: Value) -> StatusCode {
    let batch = json!({"first": first, "events": events});
    post(pod, "events", batch).await.status()
}

fn found(attribute: &str, drv: &Drv) -> Value {
    json!({"type": "output_found", "attribute": attribute, "derivation": drv.path})
}

async fn list(response: Response) -> Vec<String> {
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
}

async fn needed(pod: &Pod<'_>) -> Needed {
    let request = pod.server.http.get(pod.url("needed"));
    let response = request.bearer_auth(&pod.token).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
}

async fn missing_sources(pod: &Pod<'_>) -> Vec<String> {
    let sources = needed(pod).await.sources;
    sources.iter().map(StorePath::to_string).collect()
}

#[sqlx::test(migrations = false)]
async fn the_graph_comes_from_the_files(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let (library, program) = graph();
    let both = json!([library.path, program.path]);
    assert_eq!(
        list(post(&pod, "derivations/missing", both.clone()).await)
            .await
            .len(),
        2
    );

    assert_eq!(put(&pod, &[&program]).await, StatusCode::CONFLICT);
    let lie = Drv {
        path: library.path.clone(),
        contents: program.contents.clone(),
    };
    assert_eq!(put(&pod, &[&lie]).await, StatusCode::BAD_REQUEST);
    assert_eq!(put(&pod, &[&library, &program]).await, OK);
    // Again, as after a lost answer.
    assert_eq!(put(&pod, &[&library, &program]).await, OK);
    assert!(
        list(post(&pod, "derivations/missing", both).await)
            .await
            .is_empty()
    );

    let edges: Vec<(String, String, Vec<String>)> = query_as(
        "SELECT a.name, b.name, outputs FROM derivation_inputs
         JOIN derivations a ON a.id = derivation_id JOIN derivations b ON b.id = input_id",
    )
    .fetch_all(&server.pool)
    .await
    .unwrap();
    assert_eq!(
        edges,
        [("program".into(), "library".into(), vec!["out".into()])]
    );
}

#[sqlx::test(migrations = false)]
async fn a_derivation_cannot_claim_the_path_of_another(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let forged = forged(PROGRAM_OUT);
    assert_eq!(put(&pod, &[&forged]).await, StatusCode::BAD_REQUEST);
    let stored: i64 = query_scalar("SELECT count(*) FROM derivations")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test(migrations = false)]
async fn only_files_of_what_has_to_be_built_are_kept(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let (library, program) = graph();
    // The graph comes first.
    assert_eq!(put_files(&pod, &[&library]).await, StatusCode::CONFLICT);
    assert_eq!(put(&pod, &[&library, &program]).await, OK);
    assert_eq!(
        events(&pod, 1, json!([found("program", &program)])).await,
        OK
    );
    let both = [program.path.clone(), library.path.clone()];
    assert_eq!(needed(&pod).await.derivations, both);

    let builder = Pod::builder(&server, "private", None, LIBRARY_OUT).await;
    assert_eq!(builder.add(LIBRARY_OUT, b"library", &[]).await, OK);
    assert_eq!(needed(&pod).await.derivations, both[..1]);
    assert_eq!(put_files(&pod, &[&program]).await, OK);
    assert!(needed(&pod).await.derivations.is_empty());

    let id: Uuid = query_scalar(
        "SELECT bundle_id FROM scope_derivations JOIN derivations ON id = derivation_id
         WHERE name = 'program'",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap();
    let file = Path::from(format!("derivations/{}.zst", id.simple()));
    let file = server
        .files
        .get(&file)
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let mut plain = ZstdDecoder::new(Vec::new());
    plain.write_all(&file).await.unwrap();
    plain.shutdown().await.unwrap();
    let stored = DerivationStream::default()
        .read(&plain.into_inner())
        .unwrap();
    assert_eq!(stored, [(program.path, program.contents)]);
}

#[sqlx::test(migrations = false)]
async fn a_builder_gets_only_the_files_of_its_step(pool: PgPool) {
    let server = Server::start(pool).await;
    let evaluator = Pod::evaluator(&server, "private", None).await;
    let (library, program) = graph();
    assert_eq!(put(&evaluator, &[&library, &program]).await, OK);
    // One bundle has both, and another one has the library again.
    assert_eq!(put_files(&evaluator, &[&library, &program]).await, OK);
    assert_eq!(put_files(&evaluator, &[&library]).await, OK);

    let both = [LIBRARY, PROGRAM].map(|drv| drv.replace(".drv", ""));
    for (names, after) in [
        (&both[..], vec![library.path.clone()]),
        (&both[1..], vec![]),
    ] {
        let step: i64 = query_scalar(
            "WITH step AS (
                 INSERT INTO steps (scope_id, kind, state)
                 SELECT scope_id, 'output', 'ready' FROM scope_derivations LIMIT 1
                 RETURNING id, scope_id
             ), added AS (
                 INSERT INTO step_derivations (step_id, scope_id, derivation_id)
                 SELECT step.id, scope_id, derivations.id FROM step, derivations
                 WHERE path::text = ANY ($1)
             )
             SELECT id FROM step",
        )
        .bind(
            names
                .iter()
                .map(|name| format!("{name}.drv"))
                .collect::<Vec<_>>(),
        )
        .fetch_one(&server.pool)
        .await
        .unwrap();
        let builder = Pod::start(&server, Work::Step(step)).await;
        let derivations: Vec<StepDerivation> =
            serde_json::from_slice(&get_step(&builder, "step").await).unwrap();
        let found = derivations
            .iter()
            .find(|d| d.derivation == program.path)
            .unwrap();
        assert_eq!(derivations.len(), names.len());
        assert_eq!(found.after, after);
        assert_eq!(found.outputs, [PROGRAM_OUT.parse().unwrap()]);
        // The library's output is needed either way, and it is in a cache in the second case.
        let inputs: Vec<&str> = found.inputs.iter().map(StorePath::as_str).collect();
        assert_eq!(inputs, [SOURCES[0], LIBRARY_OUT]);

        let recipes = get_step(&builder, "step/recipes").await;
        let mut decoder = ZstdDecoder::new(Vec::new());
        decoder.write_all(&recipes).await.unwrap();
        decoder.shutdown().await.unwrap();
        let mut recipes = DerivationStream::default()
            .read(&decoder.into_inner())
            .unwrap();
        recipes.sort();
        let expected = [&program, &library].map(|drv| (drv.path.clone(), drv.contents.clone()));
        assert_eq!(recipes, expected[..names.len()]);

        query("UPDATE step_derivations SET state = 'cancelled'")
            .execute(&server.pool)
            .await
            .unwrap();
    }
    let request = server
        .http
        .get(evaluator.url("step"))
        .bearer_auth(&evaluator.token);
    assert_eq!(
        request.send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = false)]
async fn a_builder_asks_for_more_memory(pool: PgPool) {
    let mut server = Server::start(pool).await;
    let evaluator = Pod::evaluator(&server, "private", None).await;
    let step: i64 = query_scalar(
        "INSERT INTO steps (scope_id, kind, state) SELECT id, 'output', 'ready' FROM scopes LIMIT 1
         RETURNING id",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap();
    let builder = Pod::start(&server, Work::Step(step)).await;
    let report = |limit, needs_more| json!({"limit": limit, "used": 77, "needsMore": needs_more});
    let refused = post(&evaluator, "step/memory", report(1, true)).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    for (limit, needs_more) in [(4096, true), (8192, false)] {
        let response = post(&builder, "step/memory", report(limit, needs_more)).await;
        assert_eq!(response.status(), OK);
        let known: i64 = query_scalar("SELECT memory FROM steps")
            .fetch_one(&server.pool)
            .await
            .unwrap();
        assert_eq!(known, limit);
    }
    let attempt = query_scalar("SELECT id FROM attempts WHERE step_id IS NOT NULL")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    drop((evaluator, builder));
    let shown: (i64, i64, i32) = query_as(
        "SELECT memory_limit, memory_used, memory_growths FROM attempts WHERE step_id IS NOT NULL",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap();
    assert_eq!(shown, (8192, 77, 1));
    let request = server.memory_requests.try_recv().unwrap();
    assert_eq!((request.attempt, request.limit), (attempt, 4096));
    assert!(server.memory_requests.try_recv().is_err());
}

async fn get_step(pod: &Pod<'_>, endpoint: &str) -> Vec<u8> {
    let request = pod
        .server
        .http
        .get(pod.url(endpoint))
        .bearer_auth(&pod.token);
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.bytes().await.unwrap().to_vec()
}

#[sqlx::test(migrations = false)]
async fn a_pull_request_keeps_its_own_files(pool: PgPool) {
    let server = Server::start(pool).await;
    let (library, _) = graph();
    let seven = Pod::evaluator(&server, "private", Some(7)).await;
    assert_eq!(put(&seven, &[&library]).await, OK);
    assert_eq!(put_files(&seven, &[&library]).await, OK);

    let eight = Pod::evaluator(&server, "private", Some(8)).await;
    assert_eq!(put_files(&eight, &[&library]).await, StatusCode::CONFLICT);
    assert_eq!(put(&eight, &[&library]).await, OK);
    assert_eq!(events(&eight, 1, json!([found("x", &library)])).await, OK);
    assert_eq!(needed(&eight).await.derivations, [library.path]);
}

#[sqlx::test(migrations = false)]
async fn damaged_streams_are_refused(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    for body in [b"not zstd".to_vec(), compress(b"\x05\0\0\0x").await] {
        let request = server.http.put(pod.url("derivations"));
        let response = request
            .bearer_auth(&pod.token)
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[sqlx::test(migrations = false)]
async fn an_endless_upload_is_refused_at_once(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let library = drv(LIBRARY);
    assert_eq!(put(&pod, &[&library]).await, OK);
    let nothing = Drv {
        path: library.path.clone(),
        contents: Vec::new(),
    };
    for (endpoint, repeated) in [
        ("derivations", &nothing),
        ("derivations/files", &nothing),
        ("derivations/files", &library),
    ] {
        let mut plain = Vec::new();
        for _ in 0..1000 {
            DerivationStream::write(&repeated.path, &repeated.contents, &mut plain).unwrap();
        }
        // Gigabytes of this are only a few megabytes when compressed.
        let plain = Bytes::from(plain);
        let endless = stream::repeat_with(move || Ok::<_, std::io::Error>(plain.clone()));
        let endless = ReaderStream::new(ZstdEncoder::new(StreamReader::new(endless)));
        let request = server.http.put(pod.url(endpoint));
        let request = request.bearer_auth(&pod.token);
        let request = request.body(Body::wrap_stream(endless)).send();
        let answer = timeout(Duration::from_secs(20), request).await.unwrap();
        // The server may close the connection before it is read.
        if let Ok(answer) = answer {
            assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{endpoint}");
        }
    }
}

#[sqlx::test(migrations = false)]
async fn only_sources_of_what_is_not_built_yet_are_needed(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let (library, program) = graph();
    assert_eq!(put(&pod, &[&library, &program]).await, OK);
    assert!(missing_sources(&pod).await.is_empty());
    assert_eq!(
        events(&pod, 1, json!([found("program", &program)])).await,
        OK
    );
    assert_eq!(missing_sources(&pod).await, SOURCES);

    let builder = Pod::builder(&server, "private", None, LIBRARY_OUT).await;
    assert_eq!(builder.add(LIBRARY_OUT, b"library", &[]).await, OK);
    assert_eq!(missing_sources(&pod).await, SOURCES[..1]);
    let builder = Pod::builder(&server, "private", None, PROGRAM_OUT).await;
    assert_eq!(
        builder.add(PROGRAM_OUT, b"program", &[LIBRARY_OUT]).await,
        OK
    );
    assert!(missing_sources(&pod).await.is_empty());
}

#[sqlx::test(migrations = false)]
async fn pull_requests_do_not_see_each_others_derivations(pool: PgPool) {
    let server = Server::start(pool).await;
    let (library, program) = graph();
    let seven = Pod::evaluator(&server, "private", Some(7)).await;
    assert_eq!(put(&seven, &[&library, &program]).await, OK);

    let eight = Pod::evaluator(&server, "private", Some(8)).await;
    let missing = list(post(&eight, "derivations/missing", json!([library.path])).await).await;
    assert_eq!(missing.len(), 1);
    assert_eq!(put(&eight, &[&program]).await, StatusCode::CONFLICT);
    let refused = events(&eight, 1, json!([found("x", &program)])).await;
    assert_eq!(refused, StatusCode::BAD_REQUEST);
    // With the full contents it is as good as its own.
    assert_eq!(put(&eight, &[&library, &program]).await, OK);
    assert_eq!(events(&eight, 1, json!([found("x", &program)])).await, OK);
}

#[sqlx::test(migrations = false)]
async fn results_are_stored_once(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let (library, program) = graph();
    assert_eq!(put(&pod, &[&library, &program]).await, OK);
    let results = json!([
        found("a", &library),
        {"type": "output_failed", "attribute": "b", "reason": "broken"},
        {"type": "output_skipped", "attribute": "c", "reason": "other system"},
    ]);
    assert_eq!(events(&pod, 1, results.clone()).await, OK);
    assert_eq!(events(&pod, 1, results).await, OK);
    assert_eq!(events(&pod, 1, json!([])).await, OK);
    assert_eq!(events(&pod, 9, json!([])).await, StatusCode::BAD_REQUEST);

    let stored: Vec<(String, String, Option<String>)> =
        query_as("SELECT attribute, state, system FROM outputs ORDER BY attribute")
            .fetch_all(&server.pool)
            .await
            .unwrap();
    let row = |a: &str, state: &str, system: Option<&str>| {
        (a.to_string(), state.to_string(), system.map(String::from))
    };
    assert_eq!(
        stored,
        [
            row("a", "waiting", Some("x86_64-linux")),
            row("b", "failed", None),
            row("c", "skipped", None),
        ]
    );
    let finished = json!([{"type": "finished", "error": null}]);
    assert_eq!(events(&pod, 4, finished).await, OK);
    assert_eq!(events(&pod, 1, json!([])).await, StatusCode::UNAUTHORIZED);
    let state: String = query_scalar("SELECT state FROM builds")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(state, "building");
}

#[sqlx::test(migrations = false)]
async fn a_new_attempt_starts_over(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let failed = json!([{"type": "output_failed", "attribute": "b", "reason": "broken"}]);
    assert_eq!(events(&pod, 1, failed.clone()).await, OK);
    let ending = nixsmith_store::Ending::Lost;
    server
        .database
        .end_attempt(pod.attempt, ending, None)
        .await
        .unwrap();
    let waiting = server.database.waiting_evaluations().await.unwrap();
    assert_eq!(waiting.len(), 1);
    let build = query_scalar("SELECT id FROM builds")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    let pod = Pod::start(&server, Work::Evaluation(build)).await;
    assert!(
        server
            .database
            .waiting_evaluations()
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(events(&pod, 1, failed).await, OK);
    let running = server.database.running_evaluations().await.unwrap();
    assert_eq!(running[0].lost_before, 1);
    let error = json!([{"type": "finished", "error": "syntax error"}]);
    assert_eq!(events(&pod, 2, error).await, OK);
    let build: (String, String, bool) =
        query_as("SELECT state, reason, finished_at IS NOT NULL FROM builds")
            .fetch_one(&server.pool)
            .await
            .unwrap();
    assert_eq!(build, ("failed".into(), "syntax error".into(), true));
}

#[sqlx::test(migrations = false)]
async fn a_build_has_the_warnings_of_its_newest_evaluation(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let build = query_scalar("SELECT id FROM builds");
    let build: i64 = build.fetch_one(&server.pool).await.unwrap();
    let warned = |texts: &[&str]| {
        let warnings = texts.iter().map(|text| json!({"text": text, "times": 5}));
        json!([{"type": "warned", "warnings": warnings.collect::<Vec<_>>()}])
    };
    let shown = async || {
        let database = &server.database;
        let summary = database.build_summary(build, false).await.unwrap().unwrap();
        let count = summary.warnings;
        let work = database.build_work(build).await.unwrap();
        let warnings = work.details(summary).unwrap().warnings;
        assert!(warnings.iter().all(|warning| warning.times == 5));
        let texts = warnings.into_iter().map(|warning| warning.text);
        (count, texts.collect::<Vec<String>>())
    };
    assert_eq!(shown().await, (0, vec![]));
    assert_eq!(events(&pod, 1, warned(&["b is old", "a is old"])).await, OK);
    let both = vec!["b is old".to_owned(), "a is old".to_owned()];
    assert_eq!(shown().await, (2, both));

    let ending = nixsmith_store::Ending::Lost;
    let ended = server.database.end_attempt(pod.attempt, ending, None);
    ended.await.unwrap();
    let pod = Pod::start(&server, Work::Evaluation(build)).await;
    assert_eq!(shown().await, (0, vec![]));
    assert_eq!(events(&pod, 1, warned(&["a is old"])).await, OK);
    // Also if nothing can be built.
    let error = json!([{"type": "finished", "error": "syntax error"}]);
    assert_eq!(events(&pod, 2, error).await, OK);
    assert_eq!(shown().await, (1, vec!["a is old".to_owned()]));
}

#[sqlx::test(migrations = false)]
async fn caches_of_a_flake_are_used_if_its_repo_accepts_them(pool: PgPool) {
    let server = Server::start(pool).await;
    serve_repo(&server, "private", FakeHost::new("http://git")).await;
    let upstreams = async || {
        let cache = server.caches.borrow()[&CacheName("private".into())].clone();
        let all = cache.all_upstreams(&server.database).await.unwrap();
        let urls = all.into_iter().map(|upstream| upstream.url);
        urls.collect::<Vec<_>>()
    };
    let public = format!("{}/public", server.url);
    let key = server.key.public().to_string();
    let named = |urls: &[&str]| json!([{"type": "caches_named", "urls": urls, "public_keys": [key, "broken"]}]);

    let trusted = Pod::evaluator(&server, "private", None).await;
    let urls = [
        "https://flake.example",
        "s3://bucket",
        "https://nixsmith.example/cache/private",
        // Already an upstream of the cache.
        &format!("{public}/"),
    ];
    assert_eq!(events(&trusted, 1, named(&urls)).await, OK);
    let expected = [public.as_str(), "https://flake.example"];
    assert_eq!(upstreams().await, expected);

    let untrusted = Pod::evaluator(&server, "private", Some(7)).await;
    let other = named(&["https://other.example"]);
    assert_eq!(events(&untrusted, 1, other).await, OK);
    assert_eq!(upstreams().await, expected);

    for (off, on) in [
        (
            "UPDATE flake_caches SET named_at = now() - interval '8 days'",
            "UPDATE flake_caches SET named_at = now()",
        ),
        (
            "UPDATE repos SET accept_flake_config = false",
            "UPDATE repos SET accept_flake_config = true",
        ),
    ] {
        query(off).execute(&server.pool).await.unwrap();
        assert_eq!(upstreams().await, [public.as_str()]);
        query(on).execute(&server.pool).await.unwrap();
        assert_eq!(upstreams().await, expected);
    }
}

#[sqlx::test(migrations = false)]
async fn builders_cannot_act_as_evaluators(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::builder(&server, "private", None, LIBRARY_OUT).await;
    let (library, _) = graph();
    assert_eq!(put(&pod, &[&library]).await, StatusCode::NOT_FOUND);
    assert_eq!(events(&pod, 1, json!([])).await, StatusCode::NOT_FOUND);
    let git = pod
        .server
        .http
        .get(pod.url("git/repo.git/info/refs?service=git-upload-pack"));
    let status = git.bearer_auth(&pod.token).send().await.unwrap().status();
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn an_evaluator_cannot_read_the_next_repo_of_its_resource(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    // Nothing answers there.
    let git_host = FakeHost::new("http://127.0.0.1:1");
    let refs = async || {
        let url = pod.url("git/repo.git/info/refs?service=git-upload-pack");
        let request = server.http.get(url).basic_auth("pod", Some(&pod.token));
        request.send().await.unwrap().status()
    };
    serve_repo(&server, "private", git_host.clone()).await;
    assert_eq!(refs().await, StatusCode::BAD_GATEWAY);
    serve_repo_as(&server, "private", "other", git_host).await;
    assert_eq!(refs().await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn the_server_adds_the_git_credentials(pool: PgPool) {
    let server = Server::start(pool).await;
    let pod = Pod::evaluator(&server, "private", None).await;
    let host = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = host.local_addr().unwrap();
    let get = |query: &str| {
        let url = pod.url(&format!("git/repo.git/info/refs?service={query}"));
        server.http.get(url).basic_auth("pod", Some(&pod.token))
    };
    let unknown = get("git-upload-pack").send().await.unwrap().status();
    assert_eq!(unknown, StatusCode::NOT_FOUND);

    let git_host = FakeHost::new(&format!("http://{address}"));
    serve_repo(&server, "private", git_host).await;
    let push = get("git-receive-pack").send().await.unwrap().status();
    assert_eq!(push, StatusCode::NOT_FOUND);

    let request = tokio::spawn(async move {
        let (mut connection, _) = host.accept().await.unwrap();
        let mut request = vec![0; 4096];
        let count = connection.read(&mut request).await.unwrap();
        let answer = b"HTTP/1.1 200 OK\r\ncontent-type: x-git\r\ncontent-length: 4\r\n\r\nrefs";
        connection.write_all(answer).await.unwrap();
        String::from_utf8(request[..count].to_vec()).unwrap()
    });
    let answer = get("git-upload-pack")
        .header("git-protocol", "version=2")
        .send()
        .await
        .unwrap();
    assert_eq!(answer.headers()["content-type"], "x-git");
    assert_eq!(answer.text().await.unwrap(), "refs");
    let request = request.await.unwrap();
    assert!(request.starts_with("GET /owner/private.git/info/refs?service=git-upload-pack "));
    // "nixsmith:host-token"
    assert!(request.contains("authorization: Basic bml4c21pdGg6aG9zdC10b2tlbg=="));
    assert!(request.contains("git-protocol: version=2"));
    assert!(!request.contains(&pod.token));
}
