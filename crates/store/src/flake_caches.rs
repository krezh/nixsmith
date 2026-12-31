use nixsmith_core::CacheName;
use sqlx::{PgConnection, query, query_as};

use crate::Database;

/// A cache that a flake names in its `nixConfig`.
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct FlakeCache {
    pub url: String,
    pub public_keys: Vec<String>,
}

impl Database {
    /// What the flakes of this cache's repos name, as long as their settings accept it. Repos
    /// that share a cache share results, so they also need the same caches.
    pub async fn flake_caches(&self, cache: &CacheName) -> Result<Vec<FlakeCache>, sqlx::Error> {
        query_as(
            "SELECT url, coalesce(array_agg(DISTINCT key) FILTER (WHERE key IS NOT NULL), '{}')
                 AS public_keys
             FROM flake_caches JOIN repos ON repos.id = repo_id JOIN caches ON caches.id = cache_id
             LEFT JOIN LATERAL unnest(public_keys) AS key ON true
             WHERE caches.name = $1 AND accept_flake_config AND repos.inactive_since IS NULL
                 AND named_at > now() - interval '7 days'
             GROUP BY url ORDER BY url",
        )
        .bind(&cache.0)
        .fetch_all(self.pool())
        .await
    }
}

/// Does nothing for an untrusted build, whatever its pod says.
pub async fn save_flake_caches(
    connection: &mut PgConnection,
    build: i64,
    urls: &[String],
    public_keys: &[String],
) -> Result<(), sqlx::Error> {
    query(
        "INSERT INTO flake_caches (repo_id, url, public_keys)
         SELECT DISTINCT repos.id, url, $3::text[]
         FROM builds JOIN repos ON repos.id = builds.repo_id
         JOIN scopes ON scopes.id = builds.scope_id CROSS JOIN unnest($2::text[]) AS url
         WHERE builds.id = $1 AND scopes.pull_request IS NULL AND accept_flake_config
         ON CONFLICT (repo_id, url) DO UPDATE SET
             public_keys = excluded.public_keys, named_at = now()",
    )
    .bind(build)
    .bind(urls)
    .bind(public_keys)
    .execute(connection)
    .await?;
    Ok(())
}
