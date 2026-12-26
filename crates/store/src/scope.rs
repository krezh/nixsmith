use nixsmith_core::CacheName;
use sqlx::{query, query_scalar};

use crate::Database;

/// A row in `scopes`. Every query about results takes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopeId(pub i64);

impl Database {
    /// The scope of a cache's trusted results. Nothing if the cache does not exist.
    pub async fn trusted_scope(&self, cache: &CacheName) -> Result<Option<ScopeId>, sqlx::Error> {
        let find = "SELECT scopes.id FROM scopes JOIN caches ON caches.id = scopes.cache_id
             WHERE caches.name = $1 AND scopes.repo_id IS NULL";
        let id = query_scalar(find)
            .bind(&cache.0)
            .fetch_optional(self.pool())
            .await?;
        if id.is_some() {
            return Ok(id.map(ScopeId));
        }
        query("INSERT INTO scopes (cache_id) SELECT id FROM caches WHERE name = $1 ON CONFLICT DO NOTHING")
            .bind(&cache.0)
            .execute(self.pool())
            .await?;
        let id = query_scalar(find)
            .bind(&cache.0)
            .fetch_optional(self.pool())
            .await?;
        Ok(id.map(ScopeId))
    }
}
