mod support;

use futures::TryStreamExt;
use nixsmith_core::views::{BuildDetails, DerivationDetails, LogLines, StepLines};
use nixsmith_logs::archive;
use nixsmith_store::ObjectStorage;
use object_store::ObjectStore;
use reqwest::StatusCode;
use sqlx::{PgPool, query, query_scalar};
use support::events::Events;
use support::site::{ALEX, Site, VISITOR, recipe};
use tokio::io::AsyncWriteExt;

fn log_of(build: i64, name: &str) -> String {
    format!("builds/{build}/logs/{}", recipe(name))
}

async fn text(site: &Site, path: &str) -> String {
    let response = site.get(path, Some(ALEX)).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    response.text().await.unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_log_can_be_followed_while_it_is_written(pool: PgPool) {
    let site = Site::new(pool).await;
    let follow = format!("{}?follow=true", log_of(site.open, "shared"));
    // Before there is a pod.
    let mut events = Events::open(site.get(&follow, None)).await;
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "one\n").await.is_success());
    let first = events.next().await.unwrap();
    let lines: LogLines = first.json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("one\n", true));

    assert!(pod.log("shared", 4, "two\n").await.is_success());
    let lines: LogLines = events.next().await.unwrap().json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("two\n", false));

    site.finish(site.shared_step).await;
    assert_eq!(events.next().await.unwrap().name, "end");
    assert_eq!(events.next().await, None);

    // A browser that was away for a moment gets only what it missed.
    let again = site.get(&follow, None).header("last-event-id", &first.id);
    let lines: LogLines = Events::open(again).await.next().await.unwrap().json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("two\n", false));
}

#[sqlx::test(migrations = false)]
async fn the_log_of_a_lost_pod_is_replaced_by_the_next_one(pool: PgPool) {
    let site = Site::new(pool).await;
    let follow = format!("{}?follow=true", log_of(site.open, "shared"));
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "lost\n").await.is_success());
    let mut events = Events::open(site.get(&follow, None)).await;
    assert_eq!(
        events.next().await.unwrap().json::<LogLines>().text,
        "lost\n"
    );

    query("UPDATE attempts SET state = 'lost', finished_at = now() WHERE id = $1")
        .bind(pod.attempt)
        .execute(&site.server.pool)
        .await
        .unwrap();
    // The log stays readable until the next pod has one.
    assert_eq!(text(&site, &log_of(site.open, "shared")).await, "lost\n");
    query("UPDATE steps SET state = 'ready' WHERE id = $1")
        .bind(site.shared_step)
        .execute(&site.server.pool)
        .await
        .unwrap();
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "again\n").await.is_success());
    let lines: LogLines = events.next().await.unwrap().json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("again\n", true));
}

#[sqlx::test(migrations = false)]
async fn a_finished_log_is_the_same_in_s3(pool: PgPool) {
    let site = Site::new(pool).await;
    let pod = site.pod(site.shared_step).await;
    // Longer than one piece, and with letters of several bytes.
    let part = "größe\n".repeat(20_000);
    let mut whole = String::new();
    for _ in 0..3 {
        let start = whole.len() as u64;
        assert!(pod.log("shared", start, &part).await.is_success());
        whole.push_str(&part);
    }
    let path = log_of(site.closed, "shared");
    assert_eq!(text(&site, &path).await, whole);
    let end = text(&site, &format!("{path}?last=3")).await;
    assert_eq!(end, "größe\n".repeat(3));
    assert_eq!(text(&site, &format!("{path}?last=0")).await, "");

    let storage = ObjectStorage::new(site.server.files.clone());
    archive(&site.server.database, &storage).await.unwrap();
    let count = "SELECT count(*) FROM log_chunks";
    let chunks: i64 = query_scalar(count)
        .fetch_one(&site.server.pool)
        .await
        .unwrap();
    assert_ne!(chunks, 0, "the pod is still writing");

    site.finish(site.shared_step).await;
    archive(&site.server.database, &storage).await.unwrap();
    let chunks: i64 = query_scalar(count)
        .fetch_one(&site.server.pool)
        .await
        .unwrap();
    assert_eq!(chunks, 0);
    assert_eq!(text(&site, &path).await, whole);

    let mut events = Events::open(site.get(&format!("{path}?follow=true"), Some(ALEX))).await;
    let mut followed = String::new();
    while let Some(event) = events.next().await {
        if event.name == "lines" {
            followed.push_str(&event.json::<LogLines>().text);
        }
    }
    assert!(followed == whole);
}

async fn start(site: &Site, step: i64) {
    query("UPDATE step_derivations SET state = 'building', started_at = now() WHERE step_id = $1")
        .bind(step)
        .execute(&site.server.pool)
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
async fn one_connection_follows_every_log_of_a_build(pool: PgPool) {
    let site = Site::new(pool).await;
    let path = format!("builds/{}/logs/events", site.closed);
    assert_eq!(site.status(&path, None).await, StatusCode::NOT_FOUND);
    let shared = site.pod(site.shared_step).await;
    start(&site, site.shared_step).await;
    // Only the end of what was written before.
    let long = "before\n".repeat(5000);
    let half = long.len() as u64;
    assert!(shared.log("shared", 0, &long).await.is_success());
    assert!(shared.log("shared", half, &long).await.is_success());
    let mut events = Events::open(site.get(&path, Some(VISITOR))).await;
    let first: StepLines = events.next().await.unwrap().json();
    assert_eq!(first.log, recipe("shared").as_str());
    assert_eq!((first.text.lines().count(), first.is_start), (200, true));

    // Another step begins.
    let secret = site.pod(site.secret_step).await;
    start(&site, site.secret_step).await;
    assert!(secret.log("secret", 0, "one\n").await.is_success());
    let lines: StepLines = events.next().await.unwrap().json();
    let expected = StepLines {
        log: recipe("secret").to_string(),
        text: "one\n".into(),
        is_start: true,
    };
    assert_eq!(lines, expected);

    // The last lines arrive although the step has ended.
    assert!(secret.log("secret", 4, "two\n").await.is_success());
    site.finish(site.secret_step).await;
    let lines: StepLines = events.next().await.unwrap().json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("two\n", false));
    assert!(shared.log("shared", 2 * half, "after\n").await.is_success());
    let lines: StepLines = events.next().await.unwrap().json();
    assert_eq!((lines.text.as_str(), lines.is_start), ("after\n", false));

    // The public build needs only one of them.
    let path = format!("builds/{}/logs/events", site.open);
    let mut events = Events::open(site.get(&path, None)).await;
    let first: StepLines = events.next().await.unwrap().json();
    assert_eq!(first.log, recipe("shared").as_str());
    assert!(first.text.ends_with("before\nafter\n"));

    let details: BuildDetails = site
        .read(&format!("builds/{}", site.closed), Some(ALEX))
        .await;
    let steps = &details.outputs[1].progress.steps;
    assert_eq!((steps.len(), steps[0].name.as_str()), (1, "shared"));
    assert!(steps[0].finished_at.is_none());
    assert!(details.outputs[0].progress.steps[0].finished_at.is_some());
}

#[sqlx::test(migrations = false)]
async fn parts_can_repeat_but_not_be_missing(pool: PgPool) {
    let site = Site::new(pool).await;
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "one\n").await.is_success());
    assert!(pod.log("shared", 0, "one\n").await.is_success());
    let gap = pod.log("shared", 8, "three\n").await;
    assert_eq!(gap, StatusCode::BAD_REQUEST);
    let other = pod.log("secret", 0, "not mine\n").await;
    assert_eq!(other, StatusCode::BAD_REQUEST);
    assert_eq!(text(&site, &log_of(site.open, "shared")).await, "one\n");
}

#[sqlx::test(migrations = false)]
async fn who_sees_one_repo_cannot_read_the_logs_of_the_other(pool: PgPool) {
    let site = Site::new(pool).await;
    let shared = site.pod(site.shared_step).await;
    assert!(shared.log("shared", 0, "for both\n").await.is_success());
    let secret = site.pod(site.secret_step).await;
    assert!(secret.log("secret", 0, "hidden\n").await.is_success());

    let not_found = StatusCode::NOT_FOUND;
    let shared = log_of(site.open, "shared");
    assert_eq!(site.status(&shared, None).await, StatusCode::OK);
    for hidden in [
        log_of(site.closed, "shared"),
        log_of(site.closed, "secret"),
        // The build that is visible does not need it.
        log_of(site.open, "secret"),
        format!("builds/{}/logs/evaluation", site.closed),
        format!("builds/{}/derivations", site.closed),
    ] {
        assert_eq!(site.status(&hidden, None).await, not_found, "{hidden}");
        let follow = format!("{hidden}?follow=true");
        assert_ne!(site.status(&follow, None).await, StatusCode::OK);
    }
    let secret = log_of(site.closed, "secret");
    assert_eq!(site.status(&secret, Some(VISITOR)).await, StatusCode::OK);

    let all: Vec<DerivationDetails> = site
        .read(&format!("builds/{}/derivations", site.open), None)
        .await;
    let names: Vec<&str> = all.iter().map(|found| found.name.as_str()).collect();
    assert_eq!(names, ["shared"]);
}

#[sqlx::test(migrations = false)]
async fn a_shared_step_does_not_show_what_only_the_other_repo_needs(pool: PgPool) {
    let site = Site::new(pool).await;
    query(
        "WITH hidden AS (
             INSERT INTO derivations (path, name, system) VALUES ($1, 'hidden', 'x86_64-linux')
             RETURNING id
         ), in_step AS (
             INSERT INTO step_derivations (step_id, scope_id, derivation_id)
             SELECT steps.id, scope_id, hidden.id FROM steps, hidden WHERE steps.id = $2
         )
         INSERT INTO build_derivations (build_id, derivation_id) SELECT $3, id FROM hidden",
    )
    .bind(recipe("hidden").as_str())
    .bind(site.shared_step)
    .bind(site.closed)
    .execute(&site.server.pool)
    .await
    .unwrap();
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("hidden", 0, "secret\n").await.is_success());

    let log = log_of(site.open, "hidden");
    assert_eq!(site.status(&log, None).await, StatusCode::NOT_FOUND);
    for (build, expected) in [(site.open, "shared"), (site.closed, "hidden secret shared")] {
        let all: Vec<DerivationDetails> = site
            .read(&format!("builds/{build}/derivations"), Some(ALEX))
            .await;
        let mut names: Vec<&str> = all.iter().map(|found| found.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names.join(" "), expected);
    }
    assert_eq!(
        text(&site, &log_of(site.closed, "hidden")).await,
        "secret\n"
    );
}

#[sqlx::test(migrations = false)]
async fn two_replicas_that_move_a_log_do_not_lose_it(pool: PgPool) {
    let site = Site::new(pool).await;
    let database = &site.server.database;
    let storage = ObjectStorage::new(site.server.files.clone());
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "one\ntwo\n").await.is_success());
    site.finish(site.shared_step).await;

    // The first one is slow, and reads only when the other one is done.
    let id = database.finished_logs().await.unwrap()[0];
    let key = database.begin_log_file(&id).await.unwrap();
    archive(database, &storage).await.unwrap();
    assert_eq!(database.log_text(&id, 0).await.unwrap(), "");
    let mut empty = storage.write_log(&key);
    empty.shutdown().await.unwrap();
    assert!(database.move_log(&id, &key, 0).await.unwrap());

    let path = log_of(site.open, "shared");
    assert_eq!(text(&site, &path).await, "one\ntwo\n");
    let files = async || {
        let files = site.server.files.list(None);
        files.try_collect::<Vec<_>>().await.unwrap().len()
    };
    database.delete_unused_log_files(&storage).await.unwrap();
    assert_eq!(files().await, 2);
    query("UPDATE log_uploads SET created_at = now() - interval '2 days'")
        .execute(&site.server.pool)
        .await
        .unwrap();
    database.delete_unused_log_files(&storage).await.unwrap();
    assert_eq!(files().await, 1);
    assert_eq!(text(&site, &path).await, "one\ntwo\n");
}
