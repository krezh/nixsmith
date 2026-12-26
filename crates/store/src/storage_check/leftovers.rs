use std::time::{Duration, UNIX_EPOCH};

use sqlx::query;
use uuid::Uuid;

use crate::{BundleId, ChunkId, Database, FoundFile, LogKey};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How old a file is when it is deleted because the database does not know it. Until then, a newer
/// copy of the database can still be restored.
const LEFTOVER_AGE: Duration = Duration::from_secs(7 * DAY.as_secs());
/// After this time, clean-up deletes chunks and logs whose upload did not end.
const UPLOAD_AGE: Duration = DAY;
/// After this time, clean-up deletes bundles that nothing needs.
const BUNDLE_AGE: Duration = Duration::from_secs(30 * DAY.as_secs());

/// Adds files that the database does not know, in a way that clean-up deletes them once they are a
/// week old. Those that it knows stay as they are.
impl Database {
    pub async fn add_leftover_chunks(
        &self,
        files: &[FoundFile<ChunkId>],
    ) -> Result<u64, sqlx::Error> {
        let ids: Vec<Uuid> = files.iter().map(|file| file.id.0).collect();
        let added = query(
            "INSERT INTO chunks (id, created_at)
             SELECT id, to_timestamp(started)
             FROM unnest($1::uuid[], $2::float8[]) AS file (id, started)
             ON CONFLICT DO NOTHING",
        )
        .bind(ids)
        .bind(started(files, UPLOAD_AGE))
        .execute(self.pool())
        .await?;
        Ok(added.rows_affected())
    }

    pub async fn add_leftover_bundles(
        &self,
        files: &[FoundFile<BundleId>],
    ) -> Result<u64, sqlx::Error> {
        let ids: Vec<Uuid> = files.iter().map(|file| file.id.0).collect();
        let added = query(
            "INSERT INTO derivation_bundles (id, last_needed_at)
             SELECT id, to_timestamp(started)
             FROM unnest($1::uuid[], $2::float8[]) AS file (id, started)
             ON CONFLICT DO NOTHING",
        )
        .bind(ids)
        .bind(started(files, BUNDLE_AGE))
        .execute(self.pool())
        .await?;
        Ok(added.rows_affected())
    }

    pub async fn add_leftover_logs(&self, files: &[FoundFile<LogKey>]) -> Result<u64, sqlx::Error> {
        let keys: Vec<&str> = files.iter().map(|file| file.id.0.as_str()).collect();
        let added = query(
            "INSERT INTO log_uploads (object_key, created_at)
             SELECT object_key, to_timestamp(started)
             FROM unnest($1::text[], $2::float8[]) AS file (object_key, started)
             ON CONFLICT DO NOTHING",
        )
        .bind(keys)
        .bind(started(files, UPLOAD_AGE))
        .execute(self.pool())
        .await?;
        // The upload of one of them may have ended since the files were listed.
        let used = query(
            "DELETE FROM log_uploads USING logs WHERE log_uploads.object_key = logs.object_key",
        )
        .execute(self.pool())
        .await?;
        Ok(added.rows_affected().saturating_sub(used.rows_affected()))
    }
}

/// When each file would have to be from, in seconds since 1970, for clean-up to delete it at the
/// right time, if that goes by `age`.
fn started<T>(files: &[FoundFile<T>], age: Duration) -> Vec<f64> {
    let files = files.iter().map(|file| {
        let written = file.written.duration_since(UNIX_EPOCH);
        written.unwrap_or_default().as_secs_f64() + LEFTOVER_AGE.as_secs_f64() - age.as_secs_f64()
    });
    files.collect()
}

#[cfg(test)]
#[path = "leftovers_test.rs"]
mod tests;
