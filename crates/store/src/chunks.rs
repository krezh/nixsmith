use nixsmith_core::Sha256Hash;
use sqlx::{query, query_scalar};
use uuid::Uuid;

use crate::Database;

/// A file in S3 with a part of one or more NARs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkId(pub Uuid);

impl Database {
    /// Finds a stored chunk. Clean-up then leaves it alone for long enough to use it.
    pub async fn find_chunk(&self, hash: Sha256Hash) -> Result<Option<ChunkId>, sqlx::Error> {
        let id = query_scalar(
            "UPDATE chunks SET last_needed_at = now()
             WHERE hash = $1 AND state = 'ready' RETURNING id",
        )
        .bind(hash.0)
        .fetch_optional(self.pool())
        .await?;
        Ok(id.map(ChunkId))
    }

    /// Called before anything is written to S3, so that clean-up can find unfinished uploads.
    pub async fn begin_chunk(&self) -> Result<ChunkId, sqlx::Error> {
        query_scalar("INSERT INTO chunks DEFAULT VALUES RETURNING id")
            .fetch_one(self.pool())
            .await
            .map(ChunkId)
    }

    /// Returns the chunk to use from now on. It is another one if the same contents were stored
    /// in the meantime, and then the given one is marked for deletion.
    pub async fn finish_chunk(
        &self,
        id: ChunkId,
        hash: Sha256Hash,
        file_size: u64,
    ) -> Result<ChunkId, sqlx::Error> {
        loop {
            let finished = query(
                "UPDATE chunks SET state = 'ready', last_needed_at = now(),
                     hash = $2, file_size = $3
                 WHERE id = $1 AND state = 'uploading'",
            )
            .bind(id.0)
            .bind(hash.0)
            .bind(file_size.cast_signed())
            .execute(self.pool())
            .await;
            match finished {
                Ok(result) if result.rows_affected() == 1 => return Ok(id),
                // Clean-up gave up on this upload.
                Ok(_) => return Err(sqlx::Error::RowNotFound),
                Err(error) if !is_duplicate(&error) => return Err(error),
                Err(_) => {}
            }
            if let Some(existing) = self.find_chunk(hash).await? {
                query("UPDATE chunks SET state = 'deleting' WHERE id = $1")
                    .bind(id.0)
                    .execute(self.pool())
                    .await?;
                return Ok(existing);
            }
        }
    }

    /// Called once the file is gone from S3.
    pub async fn forget_chunk(&self, id: ChunkId) -> Result<(), sqlx::Error> {
        query("DELETE FROM chunks WHERE id = $1 AND state = 'deleting'")
            .bind(id.0)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}

fn is_duplicate(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|error| error.constraint() == Some("one_ready_chunk_per_hash"))
}
