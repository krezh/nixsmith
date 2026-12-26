use nixsmith_core::ObjectId;
use sqlx::{query, query_as};
use uuid::Uuid;

use crate::Database;

/// A path that nothing needs, as far as clean-up knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnneededPath {
    /// Of the `StoredPath`.
    pub id: i64,
    pub object: ObjectId,
    /// Of the file, as clean-up saw it.
    pub last_needed: i64,
}

impl Database {
    /// Takes paths out of their caches. Changes nothing and returns false if one of them was used
    /// in the meantime, because then it needs others that may be next.
    pub async fn remove_paths(&self, paths: &[UnneededPath]) -> Result<bool, sqlx::Error> {
        let ids: Vec<i64> = paths.iter().map(|path| path.id).collect();
        let objects: Vec<Uuid> = paths.iter().map(|path| path.object.0).collect();
        let seen: Vec<i64> = paths.iter().map(|path| path.last_needed).collect();
        let mut transaction = self.pool().begin().await?;
        // Whoever uses one of them from here on has to wait, and then finds that it is gone.
        query("SELECT id FROM objects WHERE id = ANY ($1) ORDER BY id FOR UPDATE")
            .bind(&objects)
            .execute(&mut *transaction)
            .await?;
        let (is_used,): (bool,) = query_as(
            "SELECT EXISTS (
                 SELECT 1 FROM unnest($1::uuid[], $2::bigint[]) AS seen (id, last_needed)
                 JOIN objects USING (id)
                 WHERE (extract(epoch FROM last_needed_at) * 1000000)::bigint <> last_needed)",
        )
        .bind(&objects)
        .bind(seen)
        .fetch_one(&mut *transaction)
        .await?;
        if is_used {
            return Ok(false);
        }
        query(
            "DELETE FROM cache_paths USING path_info
             WHERE path_info.id = ANY ($1) AND object_id = ANY ($2)
                 AND cache_paths.scope_id = path_info.scope_id AND cache_paths.path = path_info.path",
        )
        .bind(ids)
        .bind(objects)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Forgets the sizes and references of paths, except of those that can be downloaded.
    pub async fn forget_paths(&self, ids: &[i64]) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        // An upload locks the row too. Only a new statement sees what it added.
        query("SELECT id FROM path_info WHERE id = ANY ($1) ORDER BY id FOR UPDATE")
            .bind(ids)
            .execute(&mut *transaction)
            .await?;
        query(
            "DELETE FROM path_info WHERE id = ANY ($1) AND NOT EXISTS (
                 SELECT 1 FROM cache_paths WHERE cache_paths.scope_id = path_info.scope_id
                     AND cache_paths.path = path_info.path)",
        )
        .bind(ids)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }
}
