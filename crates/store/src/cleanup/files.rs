use std::time::Duration;

use sqlx::{query, query_as, query_scalar};
use uuid::Uuid;

use super::DeleteError;
use crate::{BundleId, ChunkId, Database, LogKey, ObjectStorage};

/// How many rows or files are deleted at once. S3 takes at most 1000.
const BATCH: i64 = 1000;

impl Database {
    /// Deletes NARs that are in no cache, belong to no kept package and were not used for a day. Returns how many.
    pub async fn delete_unused_objects(&self) -> Result<u64, sqlx::Error> {
        let mut total = 0;
        loop {
            // Publishing a NAR changes its row first, so it is not among these any more.
            let deleted = query(
                "DELETE FROM objects WHERE id IN (
                     SELECT id FROM objects
                     WHERE last_needed_at < now() - interval '1 day'
                         AND NOT EXISTS (SELECT 1 FROM cache_paths WHERE object_id = objects.id)
                         AND NOT EXISTS (SELECT 1 FROM kept_packages WHERE object_id = objects.id)
                     LIMIT $1 FOR UPDATE SKIP LOCKED)",
            )
            .bind(BATCH)
            .execute(self.pool())
            .await?
            .rows_affected();
            total += deleted;
            if deleted == 0 {
                return Ok(total);
            }
        }
    }

    /// Deletes chunks that no NAR has, and uploads that never ended, with their files. Returns the
    /// bytes that this freed.
    pub async fn delete_unused_chunks(&self, storage: &ObjectStorage) -> Result<u64, DeleteError> {
        // From here on, nobody finds them, and the same contents get a new file.
        query(
            "UPDATE chunks SET state = 'deleting' WHERE id IN (
                 SELECT id FROM chunks
                 WHERE (state = 'uploading' AND created_at < now() - interval '1 day')
                     OR (state = 'ready' AND last_needed_at < now() - interval '1 day'
                         AND NOT EXISTS (SELECT 1 FROM object_chunks WHERE chunk_id = chunks.id))
                 FOR UPDATE SKIP LOCKED)",
        )
        .execute(self.pool())
        .await?;
        let mut freed = 0;
        loop {
            let chunks: Vec<(Uuid, i64)> = query_as(
                "SELECT id, coalesce(file_size, 0) FROM chunks WHERE state = 'deleting' LIMIT $1",
            )
            .bind(BATCH)
            .fetch_all(self.pool())
            .await?;
            if chunks.is_empty() {
                return Ok(freed);
            }
            let ids: Vec<Uuid> = chunks.iter().map(|(id, _)| *id).collect();
            let files: Vec<ChunkId> = ids.iter().copied().map(ChunkId).collect();
            storage.delete_chunks(&files).await?;
            query("DELETE FROM chunks WHERE id = ANY ($1) AND state = 'deleting'")
                .bind(ids)
                .execute(self.pool())
                .await?;
            freed += chunks
                .iter()
                .map(|(_, size)| size.unsigned_abs())
                .sum::<u64>();
        }
    }

    /// Deletes files with recipes that were not needed for 30 days. If one is needed after all,
    /// the flake is evaluated again.
    pub async fn delete_unused_bundles(&self, storage: &ObjectStorage) -> Result<(), DeleteError> {
        // From here on, no scope says that it has one of these files. So it does no harm if this
        // ends before all of them are deleted.
        loop {
            let mut transaction = self.pool().begin().await?;
            let bundles: Vec<Uuid> = query_scalar(
                "UPDATE derivation_bundles SET is_deleted = true WHERE id IN (
                     SELECT id FROM derivation_bundles
                     WHERE last_needed_at < now() - interval '30 days' AND NOT is_deleted
                         AND NOT EXISTS (
                         SELECT 1 FROM scope_derivations JOIN step_derivations USING (derivation_id)
                         WHERE bundle_id = derivation_bundles.id AND state IN ('waiting', 'building'))
                     LIMIT $1 FOR UPDATE SKIP LOCKED)
                 RETURNING id",
            )
            .bind(BATCH)
            .fetch_all(&mut *transaction)
            .await?;
            if bundles.is_empty() {
                break;
            }
            query("UPDATE scope_derivations SET bundle_id = NULL WHERE bundle_id = ANY ($1)")
                .bind(bundles)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
        }
        loop {
            let ids: Vec<Uuid> =
                query_scalar("SELECT id FROM derivation_bundles WHERE is_deleted LIMIT $1")
                    .bind(BATCH)
                    .fetch_all(self.pool())
                    .await?;
            if ids.is_empty() {
                return Ok(());
            }
            let bundles: Vec<BundleId> = ids.iter().copied().map(BundleId).collect();
            storage.delete_bundles(&bundles).await?;
            query("DELETE FROM derivation_bundles WHERE id = ANY ($1)")
                .bind(ids)
                .execute(self.pool())
                .await?;
        }
    }

    /// Deletes files with logs that were never finished, or that another replica wrote as well.
    pub async fn delete_unused_log_files(
        &self,
        storage: &ObjectStorage,
    ) -> Result<(), DeleteError> {
        loop {
            let mut transaction = self.pool().begin().await?;
            let files: Vec<String> = query_scalar(
                "DELETE FROM log_uploads WHERE object_key IN (
                     SELECT object_key FROM log_uploads
                     WHERE created_at < now() - interval '1 day'
                     LIMIT $1 FOR UPDATE SKIP LOCKED)
                 RETURNING object_key",
            )
            .bind(BATCH)
            .fetch_all(&mut *transaction)
            .await?;
            if files.is_empty() {
                return Ok(());
            }
            let files: Vec<LogKey> = files.into_iter().map(LogKey).collect();
            storage.delete_logs(&files).await?;
            transaction.commit().await?;
        }
    }

    pub async fn delete_old_logs(
        &self,
        storage: &ObjectStorage,
        max_age: Duration,
    ) -> Result<(), DeleteError> {
        loop {
            let mut transaction = self.pool().begin().await?;
            let logs: Vec<String> = query_scalar(
                "DELETE FROM logs WHERE object_key IN (
                     SELECT object_key FROM logs
                     WHERE created_at < now() - make_interval(secs => $1)
                     LIMIT $2 FOR UPDATE SKIP LOCKED)
                 RETURNING object_key",
            )
            .bind(max_age.as_secs_f64())
            .bind(BATCH)
            .fetch_all(&mut *transaction)
            .await?;
            if logs.is_empty() {
                return Ok(());
            }
            let logs: Vec<LogKey> = logs.into_iter().map(LogKey).collect();
            storage.delete_logs(&logs).await?;
            transaction.commit().await?;
        }
    }
}
