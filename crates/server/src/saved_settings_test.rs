use std::sync::Arc;

use kube::ResourceExt;
use nixsmith_core::CacheName;
use serde_json::{from_value, json};
use sqlx::{ConnectOptions, PgPool, query, query_scalar};

use super::*;

/// The resource `app`, which stands for this repo, and what follows from it.
fn app(repo: &str) -> (Resources, Review) {
    let repository = json!({"apiVersion": "nixsmith.dev/v1alpha1", "kind": "Repository",
        "metadata": {"name": "app"}, "spec": {"gitHostRef": {"name": "git"}, "owner": "owner",
        "name": repo, "cacheRef": {"name": "main"}}});
    let resources = Resources {
        repositories: vec![Arc::new(from_value(repository).unwrap())],
        ..Resources::default()
    };
    let cache = CacheSettings {
        name: CacheName("main".into()),
        public: false,
    };
    let repos = vec![RepoSettings {
        resource_name: resources.repositories[0].name_any(),
        git_host: "git".into(),
        owner: "owner".into(),
        name: repo.into(),
        cache: cache.name.clone(),
        public_read: false,
        accept_flake_config: false,
    }];
    let review = Review {
        caches: vec![cache],
        repos,
        ..Review::default()
    };
    (resources, review)
}

fn repo_of(settings: &SavedSettings) -> Option<&str> {
    let resources = settings.resources()?;
    Some(&resources.repositories[0].spec.name)
}

#[sqlx::test(migrations = false)]
async fn nothing_is_built_with_settings_that_are_not_saved(pool: PgPool) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let database = Database::connect(&url).await.unwrap();
    let mut settings = SavedSettings::default();
    assert_eq!(repo_of(&settings), None);
    let (resources, review) = app("old");
    assert!(settings.save(&database, &resources, &review).await);
    assert_eq!(repo_of(&settings), Some("old"));

    let run = async |sql: &'static str| query(sql).execute(&pool).await.unwrap();
    run("ALTER TABLE repos RENAME TO away").await;
    let (resources, review) = app("new");
    assert!(!settings.save(&database, &resources, &review).await);
    // The builds of the old one are still in the database, under the same resource name.
    assert_eq!(repo_of(&settings), None);

    run("ALTER TABLE away RENAME TO repos").await;
    assert!(settings.save(&database, &resources, &review).await);
    assert_eq!(repo_of(&settings), Some("new"));
    let active: Vec<String> = query_scalar("SELECT name FROM repos WHERE inactive_since IS NULL")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(active, ["new"]);
}
