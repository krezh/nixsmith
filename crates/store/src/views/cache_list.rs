use std::collections::HashMap;

use nixsmith_core::CacheName;
use nixsmith_core::views::PushedName;
use sqlx::query_as;

use super::decode::Unsigned;
use crate::Database;

impl Database {
    /// The size of the compressed results in each cache.
    pub async fn cache_sizes(&self) -> Result<HashMap<CacheName, u64>, sqlx::Error> {
        let rows: Vec<(String, i64)> = query_as(
            "SELECT name, sum(file_size)::bigint FROM (
                 SELECT DISTINCT caches.name, objects.id, file_size
                 FROM cache_paths
                 JOIN objects ON objects.id = object_id
                 JOIN scopes ON scopes.id = scope_id
                 JOIN caches ON caches.id = scopes.cache_id
             ) AS stored GROUP BY name",
        )
        .fetch_all(self.pool())
        .await?;
        let sizes = rows.into_iter();
        Ok(sizes
            .map(|(name, size)| (CacheName(name), size.unsigned()))
            .collect())
    }

    /// The newest complete push of each name.
    pub async fn pushed_names(&self) -> Result<HashMap<CacheName, Vec<PushedName>>, sqlx::Error> {
        let rows: Vec<(String, String, String, i64, i64)> = query_as(
            "SELECT cache, name, pushed_by, extract(epoch FROM completed_at)::bigint, (
                 SELECT coalesce(sum(file_size), 0)::bigint FROM push_paths
                 JOIN scopes ON scopes.cache_id = newest.cache_id AND scopes.repo_id IS NULL
                 JOIN cache_paths ON scope_id = scopes.id AND cache_paths.path = push_paths.path
                 JOIN objects ON objects.id = object_id
                 WHERE push_id = newest.id)
             FROM (
                 SELECT DISTINCT ON (cache_id, pushes.name) pushes.*, caches.name AS cache
                 FROM pushes JOIN caches ON caches.id = cache_id
                 WHERE pushes.name IS NOT NULL AND completed_at IS NOT NULL
                 ORDER BY cache_id, pushes.name, completed_at DESC
             ) AS newest ORDER BY name",
        )
        .fetch_all(self.pool())
        .await?;
        let mut names: HashMap<CacheName, Vec<PushedName>> = HashMap::new();
        for (cache, name, pushed_by, pushed_at, size) in rows {
            names.entry(CacheName(cache)).or_default().push(PushedName {
                name,
                pushed_by,
                pushed_at,
                size: size.unsigned(),
            });
        }
        Ok(names)
    }
}
