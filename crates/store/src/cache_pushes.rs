use nixsmith_core::{CacheName, PushName, StorePath};
use sqlx::{query, query_as, query_scalar};

use crate::cache_paths::parse;
use crate::needed::mark_needed;
use crate::{AddedBy, Database, ScopeId};

/// Results that someone sends from their own machine.
#[derive(Clone, Copy, Debug)]
pub struct NewPush<'a> {
    pub cache: &'a CacheName,
    /// Where the results go, in that cache.
    pub scope: ScopeId,
    pub name: Option<&'a PushName>,
    pub pushed_by: &'a AddedBy,
    /// What was asked for. Clean-up keeps it, with everything it refers to.
    pub roots: &'a [StorePath],
    /// The roots and everything they refer to.
    pub paths: &'a [StorePath],
}

impl Database {
    /// Protects the paths from clean-up until the push is complete. Nothing if the cache does not
    /// exist.
    pub async fn start_push(&self, push: &NewPush<'_>) -> Result<Option<i64>, sqlx::Error> {
        let (kind, person) = push.pushed_by.kind_and_name();
        let mut transaction = self.pool().begin().await?;
        let id: Option<i64> = query_scalar(
            "INSERT INTO pushes (cache_id, name, pushed_by_kind, pushed_by)
             SELECT id, $2, $3, $4 FROM caches WHERE name = $1 RETURNING id",
        )
        .bind(&push.cache.0)
        .bind(push.name.map(PushName::as_str))
        .bind(kind)
        .bind(person)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(id) = id else { return Ok(None) };
        query(
            "INSERT INTO push_paths (push_id, path) SELECT $1, unnest($2::text[])
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(texts(push.paths))
        .execute(&mut *transaction)
        .await?;
        query(
            "INSERT INTO roots (scope_id, path, push_id) SELECT $1, unnest($2::text[]), $3
             ON CONFLICT DO NOTHING",
        )
        .bind(push.scope.0)
        .bind(texts(push.roots))
        .bind(id)
        .execute(&mut *transaction)
        .await?;
        mark_needed(&mut transaction, &[push.scope.0], &texts(push.paths)).await?;
        transaction.commit().await?;
        Ok(Some(id))
    }

    /// Everything that belongs to a push. Nothing if the cache has no such push.
    pub async fn push_paths(
        &self,
        cache: &CacheName,
        push: i64,
    ) -> Result<Option<Vec<StorePath>>, sqlx::Error> {
        let rows: Vec<(String,)> = query_as(
            "SELECT path::text FROM push_paths
             JOIN pushes ON pushes.id = push_id JOIN caches ON caches.id = cache_id
             WHERE push_id = $1 AND caches.name = $2",
        )
        .bind(push)
        .bind(&cache.0)
        .fetch_all(self.pool())
        .await?;
        if rows.is_empty() {
            return Ok(None);
        }
        let paths = rows.iter().map(|(path,)| parse(path));
        paths.collect::<Result<_, _>>().map(Some)
    }

    /// Makes it the newest push of its name. From then on, older ones and those without a name go
    /// by age and size. Does not check that all paths have arrived.
    pub async fn complete_push(&self, push: i64) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        // One after another for each cache, so that of two pushes with the same name one is older.
        query(
            "SELECT 1 FROM caches WHERE id = (SELECT cache_id FROM pushes WHERE id = $1)
             FOR NO KEY UPDATE",
        )
        .bind(push)
        .execute(&mut *transaction)
        .await?;
        // Repeated if the answer got lost, which must not make an old push the newest.
        let completed: Option<(i64, Option<String>)> = query_as(
            "UPDATE pushes SET completed_at = clock_timestamp() WHERE id = $1 AND completed_at IS NULL
             RETURNING cache_id, name",
        )
        .bind(push)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((cache, name)) = completed else {
            return Ok(());
        };
        query(
            "DELETE FROM roots USING pushes WHERE push_id = pushes.id AND CASE
                 WHEN $3::text IS NULL THEN pushes.id = $1
                 ELSE cache_id = $2 AND name = $3 AND pushes.id <> $1 AND completed_at IS NOT NULL
             END",
        )
        .bind(push)
        .bind(cache)
        .bind(name)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }

    /// Lets clean-up remove what was pushed with the name. Returns false if there was nothing.
    pub async fn forget_push_name(
        &self,
        cache: &CacheName,
        name: &PushName,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        query("SELECT 1 FROM caches WHERE name = $1 FOR NO KEY UPDATE")
            .bind(&cache.0)
            .execute(&mut *transaction)
            .await?;
        let forgotten: Vec<i64> = query_scalar(
            "UPDATE pushes SET name = NULL FROM caches
             WHERE caches.id = cache_id AND caches.name = $1 AND pushes.name = $2
                 AND completed_at IS NOT NULL
             RETURNING pushes.id",
        )
        .bind(&cache.0)
        .bind(name.as_str())
        .fetch_all(&mut *transaction)
        .await?;
        query("DELETE FROM roots WHERE push_id = ANY ($1)")
            .bind(&forgotten)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(!forgotten.is_empty())
    }
}

fn texts(paths: &[StorePath]) -> Vec<&str> {
    paths.iter().map(StorePath::as_str).collect()
}
