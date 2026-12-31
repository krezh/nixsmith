use nixsmith_core::{CacheSettings, RepoSettings};
use sqlx::{PgConnection, query};

use crate::Database;

impl Database {
    /// Makes the database match the admin's settings. Nothing is deleted: what is no longer
    /// defined becomes inactive, and active again with its history if it returns.
    ///
    /// The cache of each repo has to be among the caches.
    pub async fn sync_settings(
        &self,
        caches: &[CacheSettings],
        repos: &[RepoSettings],
    ) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        query("UPDATE repos SET inactive_since = now() WHERE inactive_since IS NULL")
            .execute(&mut *transaction)
            .await?;
        query("UPDATE caches SET inactive_since = now() WHERE inactive_since IS NULL")
            .execute(&mut *transaction)
            .await?;
        for cache in caches {
            save_cache(&mut transaction, cache).await?;
        }
        for repo in repos {
            save_repo(&mut transaction, repo).await?;
        }
        transaction.commit().await
    }
}

async fn save_cache(
    connection: &mut PgConnection,
    cache: &CacheSettings,
) -> Result<(), sqlx::Error> {
    query(
        "INSERT INTO caches (name, public) VALUES ($1, $2)
         ON CONFLICT (name) DO UPDATE SET public = excluded.public, inactive_since = NULL",
    )
    .bind(&cache.name.0)
    .bind(cache.public)
    .execute(connection)
    .await?;
    Ok(())
}

async fn save_repo(connection: &mut PgConnection, repo: &RepoSettings) -> Result<(), sqlx::Error> {
    query(
        "INSERT INTO repos
             (resource_name, git_host, owner, name, cache_id, public_read, accept_flake_config)
         VALUES ($1, $2, $3, $4, (SELECT id FROM caches WHERE name = $5), $6, $7)
         ON CONFLICT (git_host, lower(owner), lower(name)) DO UPDATE SET
             resource_name = excluded.resource_name,
             owner = excluded.owner,
             name = excluded.name,
             cache_id = excluded.cache_id,
             public_read = excluded.public_read,
             accept_flake_config = excluded.accept_flake_config,
             inactive_since = NULL",
    )
    .bind(&repo.resource_name)
    .bind(&repo.git_host)
    .bind(&repo.owner)
    .bind(&repo.name)
    .bind(&repo.cache.0)
    .bind(repo.public_read)
    .bind(repo.accept_flake_config)
    .execute(connection)
    .await?;
    Ok(())
}
