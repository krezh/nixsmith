use nixsmith_core::{ObjectId, Sha256Hash};
use sqlx::{query, query_scalar};
use uuid::Uuid;

use crate::cache_paths::parse;
use crate::{ChunkId, Database};

/// What the server measured while a NAR was uploaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    pub nar_hash: Sha256Hash,
    pub nar_size: u64,
    /// Hash of the contents, if the NAR is a single file.
    pub contents_hash: Option<Sha256Hash>,
}

impl Database {
    /// Adds a NAR whose chunks are all stored, in their order. If the same NAR is there already,
    /// that one is returned.
    pub async fn add_object(
        &self,
        measured: &Measured,
        chunks: &[ChunkId],
    ) -> Result<ObjectId, sqlx::Error> {
        let chunks: Vec<Uuid> = chunks.iter().map(|chunk| chunk.0).collect();
        loop {
            let mut transaction = self.pool().begin().await?;
            let added = query_scalar(
                "INSERT INTO objects (nar_hash, nar_size, contents_hash, file_size)
                 SELECT $1, $2, $3, coalesce(sum(file_size), 0)::bigint
                 FROM unnest($4::uuid[]) AS chunk LEFT JOIN chunks ON chunks.id = chunk
                 ON CONFLICT (nar_hash) DO NOTHING RETURNING id",
            )
            .bind(measured.nar_hash.to_string())
            .bind(measured.nar_size.cast_signed())
            .bind(measured.contents_hash.map(|hash| hash.to_string()))
            .bind(&chunks)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some(id) = added {
                query(
                    "INSERT INTO object_chunks (object_id, position, chunk_id)
                     SELECT $1, position, chunk
                     FROM unnest($2::uuid[]) WITH ORDINALITY AS list (chunk, position)",
                )
                .bind(id)
                .bind(&chunks)
                .execute(&mut *transaction)
                .await?;
                transaction.commit().await?;
                return Ok(ObjectId(id));
            }
            let existing = query_scalar(
                "UPDATE objects SET last_needed_at = now() WHERE nar_hash = $1 RETURNING id",
            )
            .bind(measured.nar_hash.to_string())
            .fetch_optional(&mut *transaction)
            .await?;
            transaction.commit().await?;
            // Without a result, clean-up removed it at this moment.
            if let Some(id) = existing {
                return Ok(ObjectId(id));
            }
        }
    }

    /// The parts of a NAR, in their order.
    pub async fn object_chunks(&self, id: ObjectId) -> Result<Vec<ChunkId>, sqlx::Error> {
        let chunks: Vec<Uuid> = query_scalar(
            "SELECT chunk_id FROM object_chunks WHERE object_id = $1 ORDER BY position",
        )
        .bind(id.0)
        .fetch_all(self.pool())
        .await?;
        Ok(chunks.into_iter().map(ChunkId).collect())
    }

    /// Hash of the contents of an uploaded NAR, if it is a single file.
    pub async fn contents_hash(&self, id: ObjectId) -> Result<Option<Sha256Hash>, sqlx::Error> {
        let hash: Option<Option<String>> =
            query_scalar("SELECT contents_hash FROM objects WHERE id = $1")
                .bind(id.0)
                .fetch_optional(self.pool())
                .await?;
        hash.flatten().map(|hash| parse(&hash)).transpose()
    }
}
