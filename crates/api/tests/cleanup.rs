mod support;

use std::time::Duration;

use futures::TryStreamExt;
use nixsmith_cache::{Cleaned, CleanupLimits, clean_up};
use nixsmith_core::views::{StartPush, StartedPush};
use nixsmith_core::{CacheName, Retention, StorePath};
use nixsmith_store::{Ending, ObjectStorage, ScopeId, UnneededPath, Work};
use object_store::ObjectStore;
use reqwest::{Method, StatusCode};
use sqlx::{AssertSqlSafe, PgPool, query, query_scalar};
use support::pod::Pod;
use support::site::{ALEX, Site, recipe};
use support::{LIBRARY, PROGRAM, SYSTEM, Server, nar_info_of};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Cleans up with a limit of 30 days for the given caches.
async fn clean(server: &Server, caches: &[&str]) -> Cleaned {
    let retention = Retention {
        max_age: Some(30 * DAY),
        max_size: None,
    };
    let caches = caches.iter().map(|name| CacheName((*name).into()));
    let limits = CleanupLimits {
        caches: caches.map(|name| (name, retention)).collect(),
        log_age: 90 * DAY,
        build_age: 365 * DAY,
    };
    let storage = ObjectStorage::new(server.files.clone());
    clean_up(&server.database, &storage, &limits).await.unwrap()
}

async fn sql(server: &Server, statement: &str) {
    sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
        .execute(&server.pool)
        .await
        .unwrap();
}

async fn count(server: &Server, table: &str) -> i64 {
    query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&server.pool)
        .await
        .unwrap()
}

/// As if nobody used anything for a year and a half.
async fn wait_long(server: &Server) {
    sql(
        server,
        "UPDATE objects SET last_needed_at = last_needed_at - interval '500 days';
         UPDATE chunks SET last_needed_at = last_needed_at - interval '500 days',
             created_at = created_at - interval '500 days';
         UPDATE derivations SET last_needed_at = last_needed_at - interval '500 days';
         UPDATE derivation_bundles SET last_needed_at = last_needed_at - interval '500 days';",
    )
    .await;
}

async fn files(server: &Server) -> usize {
    let files: Vec<_> = server.files.list(None).try_collect().await.unwrap();
    files.len()
}

/// Which of the paths are stored. Does not count as a use.
async fn stored(server: &Server) -> Vec<String> {
    query_scalar("SELECT path::text FROM cache_paths ORDER BY path")
        .fetch_all(&server.pool)
        .await
        .unwrap()
}

async fn start_push(site: &Site, name: Option<&str>, root: &str, paths: &[&str]) -> i64 {
    let push = StartPush {
        name: name.map(|name| name.parse().unwrap()),
        roots: vec![root.parse().unwrap()],
        paths: paths.iter().map(|path| path.parse().unwrap()).collect(),
    };
    let request = site.request(Method::POST, "caches/public/pushes", Some(ALEX));
    let request = request.header("content-type", "application/json");
    let request = request.body(serde_json::to_vec(&push).unwrap());
    let body = request.send().await.unwrap().bytes().await.unwrap();
    let started: StartedPush = serde_json::from_slice(&body).unwrap();
    started.id
}

async fn complete_push(site: &Site, id: i64) {
    let address = format!("caches/public/pushes/{id}/complete");
    let request = site.request(Method::POST, &address, Some(ALEX));
    let status = request.send().await.unwrap().status();
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = false)]
async fn only_one_of_two_pushes_at_once_keeps_the_name(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[]).await;
    let one = start_push(&site, Some("mars"), LIBRARY, &[LIBRARY]).await;
    let two = start_push(&site, Some("mars"), PROGRAM, &[PROGRAM]).await;
    // Slow enough that neither sees what the other did.
    sql(
        server,
        "CREATE FUNCTION wait() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN PERFORM pg_sleep(1); RETURN NULL; END $$;
         CREATE TRIGGER wait BEFORE DELETE ON roots
             FOR EACH STATEMENT EXECUTE FUNCTION wait();",
    )
    .await;
    tokio::join!(complete_push(&site, one), complete_push(&site, two));
    let kept: Vec<i64> = query_scalar("SELECT push_id FROM roots WHERE push_id IS NOT NULL")
        .fetch_all(&server.pool)
        .await
        .unwrap();
    let newest: i64 = query_scalar("SELECT id FROM pushes ORDER BY completed_at DESC LIMIT 1")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(kept, [newest]);
}

/// Gives a derivation an output.
async fn builds(site: &Site, name: &str, path: &str) {
    query(
        "INSERT INTO derivation_outputs (derivation_id, name, path)
         SELECT id, 'out', $2 FROM derivations WHERE path::text = $1",
    )
    .bind(recipe(name).as_str())
    .bind(path)
    .execute(&site.server.pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = false)]
async fn a_push_keeps_what_it_found_until_it_is_complete(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    server.add("public", LIBRARY, &[]).await;
    let id = start_push(&site, Some("mars"), PROGRAM, &[LIBRARY, PROGRAM]).await;
    // The client does not send the library, since it is there.
    wait_long(server).await;
    clean(server, &["public"]).await;
    assert_eq!(stored(server).await, [LIBRARY]);
    server.add("public", PROGRAM, &[LIBRARY]).await;
    complete_push(&site, id).await;

    // The newest push of a name stays, with what it needs.
    wait_long(server).await;
    assert_eq!(clean(server, &["public"]).await, Cleaned::default());
    assert_eq!(stored(server).await, [LIBRARY, PROGRAM]);

    server.add("public", SYSTEM, &[LIBRARY]).await;
    let id = start_push(&site, Some("mars"), SYSTEM, &[LIBRARY, SYSTEM]).await;
    complete_push(&site, id).await;
    wait_long(server).await;
    let cleaned = clean(server, &["public"]).await;
    assert_eq!(stored(server).await, [LIBRARY, SYSTEM]);
    assert_eq!(cleaned.paths, 1);
    assert!(cleaned.bytes > 0);
    assert_eq!(files(server).await, 2);
    // What the first push was about is still known, to compare them.
    assert_eq!(count(server, "path_info").await, 3);
}

#[sqlx::test(migrations = false)]
async fn a_push_that_was_given_up_keeps_nothing(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    server.add("public", LIBRARY, &[]).await;
    start_push(&site, Some("mars"), PROGRAM, &[LIBRARY, PROGRAM]).await;
    sql(
        server,
        "UPDATE pushes SET created_at = now() - interval '8 days'",
    )
    .await;
    wait_long(server).await;
    clean(server, &["public"]).await;
    assert_eq!(count(server, "pushes").await, 0);
    assert_eq!(files(server).await, 0);
    assert_eq!(count(server, "path_info").await, 0);
}

#[sqlx::test(migrations = false)]
async fn a_build_keeps_everything_it_may_need(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    // `secret` needs `shared`, which is built already, and a source.
    builds(&site, "shared", PROGRAM).await;
    builds(&site, "secret", SYSTEM).await;
    sql(
        server,
        &format!(
            "INSERT INTO derivation_inputs (derivation_id, input_id, outputs)
             SELECT a.id, b.id, '{{out}}' FROM derivations a, derivations b
             WHERE a.name = 'secret' AND b.name = 'shared';
             UPDATE derivations SET sources = '{{{LIBRARY}}}' WHERE name = 'secret';
             DELETE FROM outputs USING derivations
             WHERE derivation_id = derivations.id AND name = 'shared';"
        ),
    )
    .await;
    // One is in this cache, and the other one in its upstream.
    server.add("public", LIBRARY, &[]).await;
    server.add("private", PROGRAM, &[]).await;
    wait_long(server).await;
    let both = ["public", "private"];
    assert_eq!(clean(server, &both).await, Cleaned::default());
    assert_eq!(stored(server).await, [LIBRARY, PROGRAM]);

    sql(
        server,
        "UPDATE builds SET state = 'cancelled', finished_at = now()",
    )
    .await;
    assert_eq!(clean(server, &both).await.paths, 2);
    assert_eq!(files(server).await, 0);
}

#[sqlx::test(migrations = false)]
async fn a_branch_keeps_the_last_good_result_of_each_output(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    builds(&site, "shared", LIBRARY).await;
    builds(&site, "secret", PROGRAM).await;
    server.add("private", LIBRARY, &[]).await;
    server.add("private", PROGRAM, &[]).await;
    // An older build of `main` had both outputs. In the newest one `secret` failed, and in another
    // branch, which does not exist any more, both were built.
    let old = format!("(SELECT id FROM builds WHERE id = {})", site.closed);
    sql(
        server,
        &format!(
            "UPDATE outputs SET state = 'succeeded';
             UPDATE builds SET state = 'failed', finished_at = now() - interval '400 days';
             INSERT INTO build_refs (build_id, repo_id, kind, name, is_current, moved_at)
             SELECT id, repo_id, 'branch', 'main', false, now() - interval '400 days'
             FROM builds WHERE id = {old};
             INSERT INTO builds (repo_id, scope_id, commit_id, state, finished_at, evaluated_at)
             SELECT repo_id, scope_id, repeat('c', 40), 'failed', now() - interval '380 days', now()
             FROM builds WHERE id = {old};
             INSERT INTO build_refs (build_id, repo_id, kind, name, is_current, moved_at)
             SELECT max(id), max(repo_id), 'branch', 'main', true, now() - interval '380 days'
             FROM builds WHERE commit_id = repeat('c', 40);
             INSERT INTO outputs (build_id, attribute, system, derivation_id, state)
             SELECT (SELECT id FROM builds WHERE commit_id = repeat('c', 40)), attribute,
                 system, derivation_id, 'failed'
             FROM outputs WHERE build_id = {old} AND attribute = 'secret';"
        ),
    )
    .await;
    for step in [site.shared_step, site.secret_step] {
        sql(
            server,
            &format!("UPDATE steps SET state = 'finished', finished_at = now() WHERE id = {step}"),
        )
        .await;
    }
    wait_long(server).await;
    let cleaned = clean(server, &["private"]).await;
    // The newest build does not have `shared` any more.
    assert_eq!(stored(server).await, [PROGRAM]);
    // The build in `open` is old and at no branch. The others say what is kept, and why.
    assert_eq!((cleaned.builds, cleaned.paths), (1, 1));
    assert_eq!(count(server, "builds").await, 2);

    // Without the branch, nothing is left of them, not even the derivations.
    sql(server, "UPDATE build_refs SET is_current = false").await;
    let cleaned = clean(server, &["private"]).await;
    assert_eq!((cleaned.builds, cleaned.paths), (2, 1));
    for table in ["steps", "derivations", "path_info", "objects", "chunks"] {
        assert_eq!(count(server, table).await, 0, "{table}");
    }
    assert_eq!(files(server).await, 0);
}

#[sqlx::test(migrations = false)]
async fn an_interrupted_evaluation_does_not_replace_the_last_results(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    builds(&site, "shared", LIBRARY).await;
    builds(&site, "secret", PROGRAM).await;
    server.add("private", LIBRARY, &[]).await;
    server.add("private", PROGRAM, &[]).await;
    // The newest build of `main` was cancelled when only one of its outputs was known.
    sql(
        server,
        &format!(
            "UPDATE outputs SET state = 'succeeded';
             UPDATE builds SET state = 'succeeded', finished_at = now() - interval '400 days';
             INSERT INTO build_refs (build_id, repo_id, kind, name, is_current, moved_at)
             SELECT id, repo_id, 'branch', 'main', false, now() - interval '400 days'
             FROM builds WHERE id = {old};
             INSERT INTO builds (repo_id, scope_id, commit_id, state, finished_at)
             SELECT repo_id, scope_id, repeat('c', 40), 'cancelled', now()
             FROM builds WHERE id = {old};
             INSERT INTO build_refs (build_id, repo_id, kind, name)
             SELECT id, repo_id, 'branch', 'main' FROM builds WHERE commit_id = repeat('c', 40);
             INSERT INTO outputs (build_id, attribute, system, derivation_id, state)
             SELECT (SELECT id FROM builds WHERE commit_id = repeat('c', 40)), attribute,
                 system, derivation_id, 'cancelled'
             FROM outputs WHERE build_id = {old} AND attribute = 'secret';",
            old = site.closed
        ),
    )
    .await;
    wait_long(server).await;
    clean(server, &["private"]).await;
    assert_eq!(stored(server).await, [LIBRARY, PROGRAM]);
}

#[sqlx::test(migrations = false)]
async fn a_cache_without_limits_keeps_everything(pool: PgPool) {
    let server = Server::start(pool).await;
    for cache in ["public", "private"] {
        server.add(cache, LIBRARY, &[]).await;
        server.add(cache, PROGRAM, &[LIBRARY]).await;
    }
    wait_long(&server).await;
    clean(&server, &["public"]).await;
    // The files are shared, and one of the caches still needs them.
    assert_eq!(stored(&server).await, [LIBRARY, PROGRAM]);
    assert_eq!(files(&server).await, 2);
}

#[sqlx::test(migrations = false)]
async fn downloading_is_a_use(pool: PgPool) {
    let server = Server::start(pool).await;
    for path in [LIBRARY, PROGRAM, SYSTEM] {
        server.add("public", path, &[]).await;
    }
    let response = server.get(&format!("public/{}", nar_info_of(PROGRAM)));
    let text = response.send().await.unwrap().text().await.unwrap();
    let url = text.lines().find_map(|line| line.strip_prefix("URL: "));
    wait_long(&server).await;
    // Someone who still knows the address from before, and someone who asks for it now.
    let file = server.status(&format!("public/{}", url.unwrap())).await;
    let info = server
        .status(&format!("public/{}", nar_info_of(LIBRARY)))
        .await;
    assert_eq!((file, info), (StatusCode::OK, StatusCode::OK));
    clean(&server, &["public"]).await;
    assert_eq!(stored(&server).await, [LIBRARY, PROGRAM]);
}

#[sqlx::test(migrations = false)]
async fn nothing_goes_if_one_of_the_paths_was_used_meanwhile(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[LIBRARY]).await;
    wait_long(&server).await;
    let seen = server.database.stored_contents().await.unwrap();
    let unneeded = seen.paths.iter().map(|path| {
        let file = path.file.unwrap();
        UnneededPath {
            id: path.id,
            object: file.object,
            last_needed: file.last_needed,
        }
    });
    let unneeded: Vec<UnneededPath> = unneeded.collect();

    let scope = seen.paths[0].scope.unwrap();
    let program: StorePath = PROGRAM.parse().unwrap();
    let missing = server.database.missing_paths(&[scope], &[program]).await;
    assert_eq!(missing.unwrap(), []);
    assert!(!server.database.remove_paths(&unneeded).await.unwrap());
    assert_eq!(stored(&server).await, [LIBRARY, PROGRAM]);
}

#[sqlx::test(migrations = false)]
async fn whoever_finds_a_path_during_clean_up_can_use_it(pool: PgPool) {
    const PATHS: usize = 1200;
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    // Each path needs the one before it, so using one of them uses all of those before.
    query(
        "INSERT INTO objects (nar_hash, nar_size, file_size)
         SELECT 'sha256:' || lpad(number::text, 52, '0'), 1, 1
         FROM generate_series(1, $1) AS number",
    )
    .bind(PATHS as i32)
    .execute(&server.pool)
    .await
    .unwrap();
    sql(
        &server,
        &format!(
            "CREATE FUNCTION test_path(number integer) RETURNS text LANGUAGE sql
             RETURN lpad(number::text, 32, '0') || '-path';
             INSERT INTO path_info (scope_id, path, nar_size, refs)
             SELECT scope_id, test_path(number), 1,
                 CASE WHEN number > 1 THEN ARRAY[test_path(number - 1)] ELSE '{{}}' END
             FROM cache_paths, generate_series(1, {PATHS}) AS number;
             INSERT INTO cache_paths (scope_id, path, object_id, added_by_kind, added_by)
             SELECT path_info.scope_id, path_info.path, objects.id, 'push_token', 'ci'
             FROM path_info JOIN objects
                 ON nar_hash = 'sha256:' || lpad(ltrim(left(path_info.path::text, 32), '0'), 52, '0')
             WHERE path_info.path::text LIKE '%-path';"
        ),
    )
    .await;
    assert_eq!(count(&server, "cache_paths").await, PATHS as i64 + 1);
    wait_long(&server).await;
    let scope: i64 = query_scalar("SELECT max(scope_id) FROM cache_paths")
        .fetch_one(&server.pool)
        .await
        .unwrap();

    let database = server.database.clone();
    let user = tokio::spawn(async move {
        let mut found = Vec::new();
        for round in 0..200 {
            // Starting with the ones that go last.
            let number = 1 + round * 5;
            let path: StorePath = format!("{number:032}-path").parse().unwrap();
            let paths = [path];
            let missing = database.missing_paths(&[ScopeId(scope)], &paths).await;
            if missing.unwrap().is_empty() {
                found.push(number);
            }
        }
        found
    });
    clean(&server, &["public"]).await;
    let found = user.await.unwrap();
    // Everything up to the last one that was found is complete.
    let last = found.iter().max().copied().unwrap_or(0);
    let left: Vec<i32> = query_scalar(
        "SELECT ltrim(left(path::text, 32), '0')::integer FROM cache_paths
         WHERE path::text LIKE '%-path' ORDER BY 1",
    )
    .fetch_all(&server.pool)
    .await
    .unwrap();
    assert!(
        left.iter().copied().take(last as usize).eq(1..=last),
        "{last} was found, but {left:?} is left"
    );
}

#[sqlx::test(migrations = false)]
async fn interrupted_uploads_and_unused_recipes_go(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    server.add("public", LIBRARY, &[]).await;
    sql(
        server,
        "INSERT INTO chunks (created_at) VALUES (now() - interval '2 days'), (now());
         INSERT INTO derivation_bundles (last_needed_at)
         VALUES (now() - interval '40 days'), (now() - interval '40 days'), (now());
         INSERT INTO scope_derivations (scope_id, derivation_id, bundle_id)
         SELECT steps.scope_id, derivation_id, (SELECT id FROM derivation_bundles LIMIT 1)
         FROM steps JOIN step_derivations ON step_id = steps.id;",
    )
    .await;
    clean(server, &["public"]).await;
    // The library's, and the one that is just being uploaded.
    assert_eq!(count(server, "chunks").await, 2);
    // The new one, and the one that a waiting step needs.
    assert_eq!(count(server, "derivation_bundles").await, 2);

    site.finish(site.shared_step).await;
    site.finish(site.secret_step).await;
    clean(server, &["public"]).await;
    assert_eq!(count(server, "derivation_bundles").await, 1);
}

#[sqlx::test(migrations = false)]
async fn no_scope_has_a_recipe_whose_file_may_be_gone(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    site.finish(site.shared_step).await;
    site.finish(site.secret_step).await;
    // Something goes wrong after the files were deleted.
    sql(
        server,
        "INSERT INTO derivation_bundles (last_needed_at) VALUES (now() - interval '40 days');
         INSERT INTO scope_derivations (scope_id, derivation_id, bundle_id)
         SELECT steps.scope_id, derivation_id, (SELECT id FROM derivation_bundles)
         FROM steps JOIN step_derivations ON step_id = steps.id;
         CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE 'the connection is gone'; END $$;
         CREATE CONSTRAINT TRIGGER fail AFTER DELETE ON derivation_bundles
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION fail();",
    )
    .await;
    let storage = ObjectStorage::new(server.files.clone());
    let deleted = server.database.delete_unused_bundles(&storage).await;
    assert!(deleted.is_err());
    let used = "scope_derivations WHERE bundle_id IS NOT NULL";
    assert_eq!(count(server, used).await, 0);

    sql(server, "DROP TRIGGER fail ON derivation_bundles").await;
    let deleted = server.database.delete_unused_bundles(&storage).await;
    deleted.unwrap();
    assert_eq!(count(server, "derivation_bundles").await, 0);
}

#[sqlx::test(migrations = false)]
async fn nothing_stays_of_a_closed_pull_request(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    sql(
        server,
        "WITH scope AS (
             INSERT INTO scopes (cache_id, repo_id, pull_request)
             SELECT cache_id, id, 7 FROM repos WHERE resource_name = 'open' RETURNING id, repo_id
         ), build AS (
             INSERT INTO builds (repo_id, scope_id, commit_id, state)
             SELECT repo_id, id, repeat('c', 40), 'building' FROM scope RETURNING id, repo_id
         )
         INSERT INTO build_refs (build_id, repo_id, kind, name, target_branch)
         SELECT id, repo_id, 'pull_request', '7', 'main' FROM build;",
    )
    .await;
    server.add("private", LIBRARY, &[]).await;
    sql(
        server,
        "WITH info AS (
             UPDATE path_info SET scope_id = (SELECT id FROM scopes WHERE pull_request = 7)
         )
         UPDATE cache_paths SET scope_id = (SELECT id FROM scopes WHERE pull_request = 7)",
    )
    .await;
    let scopes = "scopes WHERE pull_request = 7";
    wait_long(server).await;
    // It is open, and this cache has no limits.
    clean(server, &[]).await;
    assert_eq!(stored(server).await, [LIBRARY]);

    // Closed, but its build still runs.
    sql(server, "UPDATE build_refs SET is_current = false").await;
    clean(server, &[]).await;
    assert_eq!(stored(server).await, [LIBRARY]);
    sql(
        server,
        "UPDATE builds SET state = 'cancelled', finished_at = now() WHERE state = 'building'",
    )
    .await;
    clean(server, &[]).await;
    assert_eq!((stored(server).await.len(), files(server).await), (0, 0));
    assert_eq!(count(server, scopes).await, 1);

    // The build is still shown until it is too old.
    sql(
        server,
        "UPDATE builds SET created_at = created_at - interval '400 days',
             finished_at = finished_at - interval '400 days'",
    )
    .await;
    clean(server, &[]).await;
    clean(server, &[]).await;
    assert_eq!(count(server, scopes).await, 0);
}

#[sqlx::test(migrations = false)]
async fn old_logs_go_before_their_builds(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    let pod = site.pod(site.shared_step).await;
    assert!(pod.log("shared", 0, "one\n").await.is_success());
    site.finish(site.shared_step).await;
    let storage = ObjectStorage::new(server.files.clone());
    nixsmith_logs::archive(&server.database, &storage)
        .await
        .unwrap();
    assert_eq!((count(server, "logs").await, files(server).await), (1, 1));
    clean(server, &[]).await;
    assert_eq!((count(server, "logs").await, files(server).await), (1, 1));

    sql(
        server,
        "UPDATE logs SET created_at = now() - interval '91 days'",
    )
    .await;
    clean(server, &[]).await;
    assert_eq!((count(server, "logs").await, files(server).await), (0, 0));
    // Unfinished builds stay, however old they are.
    sql(
        server,
        "UPDATE builds SET created_at = now() - interval '2 years'",
    )
    .await;
    clean(server, &[]).await;
    assert_eq!(count(server, "builds").await, 2);
}

#[sqlx::test(migrations = false)]
async fn recipes_that_need_each_other_go_together(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    let before = count(server, "derivations").await;
    // Each needs the one before it, or the one after it.
    for (letter, other) in [("5", "a.id - 1"), ("6", "a.id + 1")] {
        let statement = format!(
            "INSERT INTO derivations (path, name, system)
             SELECT repeat('{letter}', 32) || '-old' || i || '.drv', 'old' || i, 'x86_64-linux'
             FROM generate_series(1, 100) AS i ORDER BY i;
             INSERT INTO derivation_inputs (derivation_id, input_id, outputs)
             SELECT a.id, b.id, '{{out}}' FROM derivations a JOIN derivations b ON b.id = {other}
             WHERE starts_with(a.path::text, repeat('{letter}', 32))
                 AND starts_with(b.path::text, repeat('{letter}', 32))"
        );
        sql(server, &statement).await;
    }
    assert!(count(server, "derivation_inputs").await >= 198);
    wait_long(server).await;
    clean(server, &[]).await;
    assert_eq!(count(server, "derivations").await, before);
}

#[sqlx::test(migrations = false)]
async fn while_a_flake_is_evaluated_only_what_it_needs_stays(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    // `app` needs `library`. No build needs any of the three.
    sql(
        server,
        "INSERT INTO derivations (path, name, system)
         SELECT repeat('5', 32) || '-' || name || '.drv', name, 'x86_64-linux'
         FROM unnest(ARRAY['library', 'app', 'old']) AS name;
         INSERT INTO derivation_inputs (derivation_id, input_id, outputs)
         SELECT a.id, b.id, '{out}' FROM derivations a, derivations b
         WHERE a.name = 'app' AND b.name = 'library';
         INSERT INTO scope_derivations (scope_id, derivation_id)
         SELECT (SELECT min(scope_id) FROM builds), id FROM derivations
         WHERE name IN ('library', 'app', 'old')",
    )
    .await;
    wait_long(server).await;
    let pod = Pod::start(server, Work::Evaluation(site.open)).await;
    let scope: i64 = query_scalar("SELECT min(scope_id) FROM builds")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    // The evaluator does not send it again, and says only at the end that it is an output.
    let app: StorePath = format!("{}-app.drv", "5".repeat(32)).parse().unwrap();
    let database = &server.database;
    let (scopes, paths) = ([ScopeId(scope)], [app]);
    let missing = database.missing_derivations(&scopes, &paths);
    assert_eq!(missing.await.unwrap(), []);
    // It can take long.
    sql(
        server,
        "UPDATE attempts SET created_at = created_at - interval '5 hours';
         UPDATE derivations SET last_needed_at = last_needed_at - interval '5 hours'",
    )
    .await;
    clean(server, &[]).await;
    let names = "derivations WHERE name IN ('library', 'app')";
    assert_eq!(count(server, names).await, 2);
    assert_eq!(count(server, "derivations WHERE name = 'old'").await, 0);

    // It ended without any output.
    let ended = database.end_attempt(pod.attempt, Ending::Lost, None);
    ended.await.unwrap();
    clean(server, &[]).await;
    assert_eq!(count(server, names).await, 0);
    assert_eq!(count(server, "derivations").await, 2);
}

#[sqlx::test(migrations = false)]
async fn what_goes_during_a_request_is_not_promised(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", PROGRAM, &[]).await;
    let info = format!("public/{}", nar_info_of(PROGRAM));
    let text = server.get(&info).send().await.unwrap();
    let text = text.text().await.unwrap();
    let url = text.lines().find_map(|line| line.strip_prefix("URL: "));
    let file = format!("public/{}", url.unwrap());
    // Clean-up is first when a request wants to note that it uses the file.
    sql(
        &server,
        "CREATE TABLE removed AS SELECT * FROM cache_paths;
         CREATE FUNCTION remove() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN DELETE FROM cache_paths; RETURN NEW; END $$;
         CREATE TRIGGER remove BEFORE UPDATE ON objects
             FOR EACH ROW WHEN (NEW.last_needed_at > OLD.last_needed_at) EXECUTE FUNCTION remove();",
    )
    .await;
    for address in [&info, &file] {
        wait_long(&server).await;
        assert_eq!(server.status(address).await, StatusCode::NOT_FOUND);
        sql(&server, "INSERT INTO cache_paths SELECT * FROM removed").await;
        assert_eq!(server.status(address).await, StatusCode::OK);
    }
}

#[sqlx::test(migrations = false)]
async fn two_servers_can_clean_up_at_once(pool: PgPool) {
    let server = Server::start(pool).await;
    for path in [LIBRARY, PROGRAM, SYSTEM] {
        server.add("public", path, &[]).await;
    }
    wait_long(&server).await;
    // As when a replica takes over while the other one has not noticed it yet.
    tokio::join!(
        clean(&server, &["public"]),
        clean(&server, &["public"]),
        clean(&server, &["public"])
    );
    assert_eq!((stored(&server).await.len(), files(&server).await), (0, 0));
}
