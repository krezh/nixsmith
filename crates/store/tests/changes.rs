use std::time::Duration;

use nixsmith_core::{CacheName, CacheSettings, RepoSettings};
use nixsmith_store::{Change, Changes, Database};
use sqlx::{ConnectOptions, PgPool, query};
use tokio::time::timeout;

async fn with_one_repo(pool: &PgPool) -> (Database, i64) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let database = Database::connect(&url).await.unwrap();
    let cache = CacheSettings {
        name: CacheName("main".into()),
        public: false,
    };
    let repo = RepoSettings {
        resource_name: "flake".into(),
        git_host: "git".into(),
        owner: "owner".into(),
        name: "flake".into(),
        cache: cache.name.clone(),
        public_read: false,
        accept_flake_config: false,
    };
    let repos = [repo];
    database.sync_settings(&[cache], &repos).await.unwrap();
    let id = database.repo_ids(&repos).await.unwrap()["flake"];
    (database, id)
}

async fn next(changes: &mut Changes) -> Change {
    let wait = Duration::from_secs(10);
    timeout(wait, changes.next()).await.unwrap().unwrap()
}

#[sqlx::test(migrations = false)]
async fn each_kind_of_change_is_announced(pool: PgPool) {
    let (database, repo) = with_one_repo(&pool).await;
    let mut changes = database.changes().await.unwrap();

    let hour = Duration::from_secs(3600);
    // Only an earlier check is news.
    database.start_repo_check(repo, hour).await.unwrap();
    database.check_repo_in(repo, hour * 2).await.unwrap();
    database.check_repo_in(repo, hour / 2).await.unwrap();
    assert_eq!(next(&mut changes).await, Change::Checks);

    database.sync_settings(&[], &[]).await.unwrap();
    assert_eq!(next(&mut changes).await, Change::Settings);

    query("SELECT pg_notify('nixsmith', 'from a newer version')")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(next(&mut changes).await, Change::Unknown);
}

#[sqlx::test(migrations = false)]
async fn the_next_check_is_known(pool: PgPool) {
    let (database, repo) = with_one_repo(&pool).await;
    let due = async || database.next_repo_check(&[repo]).await.unwrap();
    assert_eq!(due().await, Some(Duration::ZERO));
    let hour = Duration::from_secs(3600);
    database.start_repo_check(repo, hour).await.unwrap();
    assert!(due().await.unwrap() > hour / 2);
    assert_eq!(database.next_repo_check(&[]).await.unwrap(), None);

    // The webhook of a removed repo is tried again after a minute, and given up after a day.
    query(
        "INSERT INTO webhooks (repo_id, git_host, state, checked_at)
         VALUES ($1, 'git', 'failed', now())",
    )
    .bind(repo)
    .execute(&pool)
    .await
    .unwrap();
    query("UPDATE webhooks SET host_id = '1', host_url = 'http://git'")
        .execute(&pool)
        .await
        .unwrap();
    database.sync_settings(&[], &[]).await.unwrap();
    let wait = due().await.unwrap();
    assert!(wait > Duration::from_secs(30) && wait <= Duration::from_secs(60));
}
