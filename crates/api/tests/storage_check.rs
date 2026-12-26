mod support;

use std::time::Duration;

use futures::TryStreamExt;
use nixsmith_cache::{
    CleanupLimits, StorageCheck, StorageCheckError, check_storage, check_that_both_have_files,
    clean_up,
};
use nixsmith_store::{Database, ObjectStorage};
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use reqwest::StatusCode;
use sqlx::{AssertSqlSafe, ConnectOptions, PgPool, query, query_scalar};
use support::site::{Site, recipe};
use support::{LIBRARY, PROGRAM, SYSTEM, Server, nar_info_of};

const OTHER: &str = "33333333333333333333333333333333-other";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

async fn check(server: &Server) -> Result<StorageCheck, StorageCheckError> {
    check_storage(&server.database, &ObjectStorage::new(server.files.clone())).await
}

async fn sql(server: &Server, statement: &str) {
    sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
        .execute(&server.pool)
        .await
        .unwrap();
}

async fn strings(server: &Server, statement: &str) -> Vec<String> {
    query_scalar(AssertSqlSafe(statement.to_owned()))
        .fetch_all(&server.pool)
        .await
        .unwrap()
}

async fn stored(server: &Server) -> Vec<String> {
    strings(server, "SELECT path::text FROM cache_paths ORDER BY path").await
}

async fn files(server: &Server) -> Vec<Path> {
    let files: Vec<_> = server.files.list(None).try_collect().await.unwrap();
    files.into_iter().map(|file| file.location).collect()
}

async fn write(server: &Server, key: &str) {
    let file = b"file".to_vec().into();
    server.files.put(&Path::from(key), file).await.unwrap();
}

/// Deletes the only file of a path, as if the bucket was from before it.
async fn lose(server: &Server, path: &str) {
    let id: String = query_scalar(
        "SELECT replace(chunk_id::text, '-', '') FROM cache_paths
         JOIN object_chunks USING (object_id) WHERE path::text = $1",
    )
    .bind(path)
    .fetch_one(&server.pool)
    .await
    .unwrap();
    let key = Path::from(format!("chunks/{}/{id}.zst", &id[..2]));
    server.files.head(&key).await.unwrap();
    server.files.delete(&key).await.unwrap();
}

#[sqlx::test(migrations = false)]
async fn a_path_without_its_file_goes_with_all_that_need_it(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[LIBRARY]).await;
    server.add("private", SYSTEM, &[PROGRAM]).await;
    server.add("public", OTHER, &[]).await;
    assert_eq!(check(&server).await.unwrap(), StorageCheck::default());

    lose(&server, LIBRARY).await;
    let found = check(&server).await.unwrap();
    assert_eq!(found.lost.chunks.len(), 1);
    assert_eq!((found.repaired.paths, found.leftovers), (3, 0));
    let mut pushes: Vec<_> = found.repaired.pushes.iter().collect();
    pushes.sort_by_key(|push| push.path.as_str());
    let pushes = pushes
        .iter()
        .map(|push| (&*push.cache.0, push.path.as_str()));
    assert_eq!(
        pushes.collect::<Vec<_>>(),
        [
            ("public", LIBRARY),
            ("public", PROGRAM),
            ("private", SYSTEM)
        ]
    );
    assert_eq!(stored(&server).await, [OTHER]);
    assert_eq!(check(&server).await.unwrap(), StorageCheck::default());

    // The same contents get a new file.
    let info = format!("public/{}", nar_info_of(LIBRARY));
    assert_eq!(server.status(&info).await, StatusCode::NOT_FOUND);
    server.add("public", LIBRARY, &[]).await;
    let text = server.get(&info).send().await.unwrap();
    let text = text.text().await.unwrap();
    let url = text.lines().find_map(|line| line.strip_prefix("URL: "));
    let file = server.get(&format!("public/{}", url.unwrap()));
    assert!(!file.send().await.unwrap().bytes().await.unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
async fn builds_that_need_a_lost_file_start_again(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    server.add("private", LIBRARY, &[]).await;
    server.add("private", PROGRAM, &[]).await;
    // `closed` is at a branch and has both, and `open` only has the library.
    for (name, path) in [("shared", LIBRARY), ("secret", PROGRAM)] {
        query(
            "INSERT INTO derivation_outputs (derivation_id, name, path)
             SELECT id, 'out', $2 FROM derivations WHERE path::text = $1",
        )
        .bind(recipe(name).as_str())
        .bind(path)
        .execute(&server.pool)
        .await
        .unwrap();
    }
    sql(
        server,
        "UPDATE cache_paths SET added_by_kind = 'attempt';
         UPDATE outputs SET state = 'succeeded';
         UPDATE steps SET state = 'finished', finished_at = now();
         UPDATE step_derivations SET state = 'succeeded', finished_at = now();
         UPDATE builds SET state = 'succeeded', finished_at = now();
         INSERT INTO build_refs (build_id, repo_id, kind, name)
         SELECT id, repo_id, 'branch', 'main' FROM builds;",
    )
    .await;
    lose(server, PROGRAM).await;
    let found = check(server).await.unwrap();
    assert_eq!(found.repaired.builds, [site.closed]);
    assert_eq!(found.repaired.pushes, []);
    let states = "SELECT state FROM builds ORDER BY repo_id";
    assert_eq!(strings(server, states).await, ["succeeded", "queued"]);
    let waiting = format!(
        "SELECT DISTINCT state FROM outputs WHERE build_id = {}",
        site.closed
    );
    assert_eq!(strings(server, &waiting).await, ["waiting"]);

    // A build that has not ended may need anything. Nothing points to `open` any more.
    sql(server, "UPDATE build_refs SET is_current = false").await;
    server.add("private", OTHER, &[]).await;
    lose(server, OTHER).await;
    let found = check(server).await.unwrap();
    assert_eq!(found.repaired.builds, [site.closed]);
    assert_eq!(strings(server, states).await, ["succeeded", "queued"]);
}

#[sqlx::test(migrations = false)]
async fn lost_recipes_and_logs_are_forgotten(pool: PgPool) {
    let site = Site::new(pool).await;
    let server = &site.server;
    sql(
        server,
        &format!(
            "INSERT INTO derivation_bundles DEFAULT VALUES;
             INSERT INTO scope_derivations (scope_id, derivation_id, bundle_id)
             SELECT (SELECT min(id) FROM scopes), derivations.id, derivation_bundles.id
             FROM derivations, derivation_bundles
             ON CONFLICT (scope_id, derivation_id) DO UPDATE SET bundle_id = excluded.bundle_id;
             INSERT INTO attempts (step_id, state, token_hash, finished_at)
             VALUES ({}, 'finished', sha256('a'), now());
             INSERT INTO logs (attempt_id, object_key, size)
             SELECT id, 'logs/a/b.zst', 1 FROM attempts;",
            site.shared_step
        ),
    )
    .await;
    let found = check(server).await.unwrap();
    assert_eq!((found.lost.bundles.len(), found.lost.logs.len()), (1, 1));
    // Without their recipes, they cannot go on.
    let mut builds = vec![site.open, site.closed];
    builds.sort_unstable();
    assert_eq!(found.repaired.builds, builds);
    let states = "SELECT DISTINCT state FROM builds";
    assert_eq!(strings(server, states).await, ["queued"]);
    let left = "SELECT object_key FROM logs
                UNION ALL SELECT bundle_id::text FROM scope_derivations WHERE bundle_id IS NOT NULL";
    assert!(strings(server, left).await.is_empty());
    assert_eq!(check(server).await.unwrap(), StorageCheck::default());
}

#[sqlx::test(migrations = false)]
async fn unknown_files_are_deleted_when_they_are_a_week_old(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    let id = "ab".repeat(16);
    let known = files(&server).await;
    write(&server, &format!("chunks/ab/{id}.zst")).await;
    write(&server, &format!("derivations/{id}.zst")).await;
    write(&server, "logs/a/b.zst").await;
    write(&server, "chunks/ab/readme.txt").await;
    write(&server, "other/file").await;
    assert_eq!(check(&server).await.unwrap().leftovers, 3);
    assert_eq!(check(&server).await.unwrap(), StorageCheck::default());

    let limits = CleanupLimits {
        caches: [].into(),
        log_age: 90 * DAY,
        build_age: 365 * DAY,
    };
    let storage = ObjectStorage::new(server.files.clone());
    for (age, left) in [("6 days", 6), ("2 days", 3)] {
        sql(
            &server,
            &format!(
                "UPDATE chunks SET created_at = created_at - interval '{age}';
                 UPDATE derivation_bundles SET last_needed_at = last_needed_at - interval '{age}';
                 UPDATE log_uploads SET created_at = created_at - interval '{age}';"
            ),
        )
        .await;
        clean_up(&server.database, &storage, &limits).await.unwrap();
        assert_eq!(files(&server).await.len(), left, "{age}");
    }
    let left = files(&server).await;
    assert!(known.iter().all(|file| left.contains(file)));
    assert_eq!(stored(&server).await, [LIBRARY]);
}

#[sqlx::test(migrations = false)]
async fn an_empty_database_is_not_used_with_a_full_bucket(pool: PgPool) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let database = Database::open(&url).await.unwrap();
    let files = std::sync::Arc::new(object_store::memory::InMemory::new());
    let storage = ObjectStorage::new(files.clone());
    let both = || check_that_both_have_files(&database, &storage);
    both().await.unwrap();
    // Not Nixsmith's.
    files
        .put(&"other/file".into(), "file".into())
        .await
        .unwrap();
    both().await.unwrap();
    files
        .put(&"logs/a/b.zst".into(), "file".into())
        .await
        .unwrap();
    let error = both().await.unwrap_err();
    assert!(matches!(error, StorageCheckError::EmptyDatabase));
    let tables: i64 =
        query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname NOT LIKE '%schema'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let system: i64 =
        query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'pg_catalog'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(tables, system, "a backup can still be restored");
    database.migrate().await.unwrap();
    let error = both().await.unwrap_err();
    assert!(matches!(error, StorageCheckError::EmptyDatabase));
}

#[sqlx::test(migrations = false)]
async fn nothing_changes_with_an_empty_bucket_or_that_of_someone_else(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    lose(&server, LIBRARY).await;
    let empty = check(&server).await.unwrap_err();
    assert!(matches!(empty, StorageCheckError::OtherBucket));
    write(&server, &format!("chunks/ab/{}.zst", "ab".repeat(16))).await;
    let other = check(&server).await.unwrap_err();
    assert!(matches!(other, StorageCheckError::OtherBucket));
    assert_eq!(stored(&server).await, [LIBRARY]);
    let chunks = "SELECT state FROM chunks";
    assert_eq!(strings(&server, chunks).await, ["ready"]);
}
