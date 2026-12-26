use std::time::Duration;

use nixsmith_core::{CacheName, CacheSettings, RepoSettings};
use nixsmith_store::Database;
use sqlx::{ConnectOptions, PgPool, query, query_as};
use tokio::time::timeout;

async fn database(pool: &PgPool) -> Database {
    let url = pool.connect_options().to_url_lossy().to_string();
    Database::connect(&url).await.unwrap()
}

fn cache(name: &str) -> CacheSettings {
    CacheSettings {
        name: CacheName(name.into()),
        public: false,
    }
}

fn repo(resource: &str, name: &str) -> RepoSettings {
    RepoSettings {
        resource_name: resource.into(),
        git_host: "git".into(),
        owner: "owner".into(),
        name: name.into(),
        cache: CacheName("main".into()),
        public_read: false,
    }
}

/// Id, resource name and whether active, oldest first.
async fn repos(database: &Database) -> Vec<(i64, String, bool)> {
    query_as("SELECT id, resource_name, inactive_since IS NULL FROM repos ORDER BY id")
        .fetch_all(database.pool())
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_repo_that_returns_keeps_its_row(pool: PgPool) {
    let database = database(&pool).await;
    let caches = [cache("main")];
    database
        .sync_settings(&caches, &[repo("a", "one")])
        .await
        .unwrap();
    let before = repos(&database).await;

    database.sync_settings(&[], &[]).await.unwrap();
    assert_eq!(repos(&database).await, [(before[0].0, "a".into(), false)]);

    database
        .sync_settings(&caches, &[repo("a", "one")])
        .await
        .unwrap();
    assert_eq!(repos(&database).await, before);
}

#[sqlx::test(migrations = false)]
async fn a_renamed_resource_or_changed_case_keeps_the_row(pool: PgPool) {
    let database = database(&pool).await;
    let caches = [cache("main")];
    database
        .sync_settings(&caches, &[repo("a", "one")])
        .await
        .unwrap();
    let id = repos(&database).await[0].0;
    database
        .sync_settings(&caches, &[repo("b", "One")])
        .await
        .unwrap();
    assert_eq!(repos(&database).await, [(id, "b".into(), true)]);
}

#[sqlx::test(migrations = false)]
async fn two_resources_can_swap_repos(pool: PgPool) {
    let database = database(&pool).await;
    let caches = [cache("main")];
    let before = [repo("a", "one"), repo("b", "two")];
    let after = [repo("a", "two"), repo("b", "one")];
    database.sync_settings(&caches, &before).await.unwrap();
    database.sync_settings(&caches, &after).await.unwrap();
    let names: Vec<String> = repos(&database).await.into_iter().map(|r| r.1).collect();
    assert_eq!(names, ["b", "a"]);
}

#[sqlx::test(migrations = false)]
async fn a_resource_with_another_repo_has_no_id_until_that_is_saved(pool: PgPool) {
    let database = database(&pool).await;
    let caches = [cache("main")];
    let (one, two) = ([repo("a", "one")], [repo("a", "two")]);
    database.sync_settings(&caches, &one).await.unwrap();
    let before = database.repo_ids(&one).await.unwrap()["a"];
    assert!(database.repo_ids(&two).await.unwrap().is_empty());

    database.sync_settings(&caches, &two).await.unwrap();
    assert!(database.repo_ids(&one).await.unwrap().is_empty());
    assert_ne!(database.repo_ids(&two).await.unwrap()["a"], before);
}

#[sqlx::test(migrations = false)]
async fn a_failed_sync_changes_nothing(pool: PgPool) {
    let database = database(&pool).await;
    let caches = [cache("main")];
    database
        .sync_settings(&caches, &[repo("a", "one")])
        .await
        .unwrap();
    let mut broken = repo("b", "two");
    broken.cache = CacheName("missing".into());
    database
        .sync_settings(&caches, &[broken])
        .await
        .unwrap_err();
    assert!(repos(&database).await[0].2);
}

#[sqlx::test(migrations = false)]
async fn one_replica_leads_at_a_time(pool: PgPool) {
    let first = database(&pool).await;
    let second = database(&pool).await;
    let mut leadership = first.lead().await.unwrap();
    leadership.check().await.unwrap();
    let mut next = Box::pin(second.lead());
    let wait = Duration::from_millis(300);
    assert!(timeout(wait, &mut next).await.is_err());
    assert!(timeout(wait, leadership.lost()).await.is_err());

    leadership.release().await;
    let mut leadership = timeout(Duration::from_secs(10), next)
        .await
        .unwrap()
        .unwrap();
    // As when PostgreSQL restarts.
    query(
        "SELECT pg_terminate_backend(pid) FROM pg_locks WHERE locktype = 'advisory' AND granted
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .execute(&pool)
    .await
    .unwrap();
    timeout(Duration::from_secs(10), leadership.lost())
        .await
        .unwrap();
}
