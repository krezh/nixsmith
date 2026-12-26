use std::collections::HashSet;

use sqlx::query_scalar;
use uuid::Uuid;

use crate::{BundleId, ChunkId, Database, LogKey};

/// Files that have to be in S3, since the database says that they are complete. Read these before
/// the files, so that one that is written meanwhile does not count as missing.
impl Database {
    /// Whether the database knows of any file, complete or not. A new database does not, and also
    /// not one without a schema.
    pub async fn knows_files(&self) -> Result<bool, sqlx::Error> {
        let has_schema: bool = query_scalar("SELECT to_regclass('chunks') IS NOT NULL")
            .fetch_one(self.pool())
            .await?;
        if !has_schema {
            return Ok(false);
        }
        query_scalar(
            "SELECT EXISTS (SELECT 1 FROM chunks) OR EXISTS (SELECT 1 FROM derivation_bundles)
                 OR EXISTS (SELECT 1 FROM logs) OR EXISTS (SELECT 1 FROM log_uploads)",
        )
        .fetch_one(self.pool())
        .await
    }

    /// Whether the database says that a cache has contents.
    pub async fn has_ready_chunks(&self) -> Result<bool, sqlx::Error> {
        query_scalar("SELECT EXISTS (SELECT 1 FROM chunks WHERE state = 'ready')")
            .fetch_one(self.pool())
            .await
    }

    /// Those whose ids start with this byte.
    pub async fn ready_chunks(&self, first_byte: u8) -> Result<HashSet<ChunkId>, sqlx::Error> {
        let (mut first, mut last) = ([0; 16], [u8::MAX; 16]);
        (first[0], last[0]) = (first_byte, first_byte);
        let ids: Vec<Uuid> =
            query_scalar("SELECT id FROM chunks WHERE state = 'ready' AND id BETWEEN $1 AND $2")
                .bind(Uuid::from_bytes(first))
                .bind(Uuid::from_bytes(last))
                .fetch_all(self.pool())
                .await?;
        Ok(ids.into_iter().map(ChunkId).collect())
    }

    pub async fn used_bundles(&self) -> Result<HashSet<BundleId>, sqlx::Error> {
        let ids: Vec<Uuid> = query_scalar(
            "SELECT DISTINCT bundle_id FROM scope_derivations WHERE bundle_id IS NOT NULL",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(ids.into_iter().map(BundleId).collect())
    }

    pub async fn stored_logs(&self) -> Result<HashSet<LogKey>, sqlx::Error> {
        let keys: Vec<String> = query_scalar("SELECT object_key FROM logs")
            .fetch_all(self.pool())
            .await?;
        Ok(keys.into_iter().map(LogKey).collect())
    }
}
