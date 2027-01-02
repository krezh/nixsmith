use std::time::Duration;

use nixsmith_core::ObjectId;
use sqlx::postgres::PgListener;
use sqlx::{PgConnection, query, query_as, query_scalar};
use uuid::Uuid;

use crate::{ChunkId, Database};

const CHANNEL: &str = "nixsmith_downloads";
/// After this many seconds without a sign of life, another server starts again.
const MAX_SILENCE: f64 = 60.0;

/// One attempt to download a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DownloadId(pub Uuid);

/// How far the download of a package is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadProgress {
    /// Nobody downloads it.
    Waiting,
    Running {
        /// The stored ones, without those before the wanted position.
        chunks: Vec<ChunkId>,
        /// How long until another server may start again.
        ends_in: Duration,
    },
    Kept(ObjectId),
    /// It could not be downloaded, or was not used for long.
    Forgotten,
}

impl Database {
    pub async fn download_progress(
        &self,
        package: Uuid,
        position: usize,
    ) -> Result<DownloadProgress, sqlx::Error> {
        let row: Option<(Option<Uuid>, Option<Uuid>, Option<f64>)> = query_as(
            "SELECT object_id, kept_downloads.id,
                 extract(epoch FROM renewed_at - now())::float8 + $2
             FROM kept_packages LEFT JOIN kept_downloads ON package_id = kept_packages.id
             WHERE kept_packages.id = $1",
        )
        .bind(package)
        .bind(MAX_SILENCE)
        .fetch_optional(self.pool())
        .await?;
        let (download, ends_in) = match row {
            None => return Ok(DownloadProgress::Forgotten),
            Some((Some(object), ..)) => return Ok(DownloadProgress::Kept(ObjectId(object))),
            Some((None, Some(download), Some(ends_in))) => (download, ends_in),
            Some(_) => return Ok(DownloadProgress::Waiting),
        };
        let chunks: Vec<Uuid> = query_scalar(
            "SELECT chunk_id FROM download_chunks WHERE download_id = $1 AND position >= $2
             ORDER BY position",
        )
        .bind(download)
        .bind(position.cast_signed() as i64)
        .fetch_all(self.pool())
        .await?;
        Ok(DownloadProgress::Running {
            chunks: chunks.into_iter().map(ChunkId).collect(),
            ends_in: Duration::try_from_secs_f64(ends_in).unwrap_or_default(),
        })
    }

    /// Nothing if another download of the package runs, or if it is not needed.
    pub async fn begin_download(&self, package: Uuid) -> Result<Option<DownloadId>, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let is_wanted: Option<bool> =
            query_scalar("SELECT object_id IS NULL FROM kept_packages WHERE id = $1 FOR UPDATE")
                .bind(package)
                .fetch_optional(&mut *transaction)
                .await?;
        if is_wanted != Some(true) {
            return Ok(None);
        }
        query(
            "DELETE FROM kept_downloads
             WHERE package_id = $1 AND renewed_at <= now() - make_interval(secs => $2)",
        )
        .bind(package)
        .bind(MAX_SILENCE)
        .execute(&mut *transaction)
        .await?;
        let id = query_scalar(
            "INSERT INTO kept_downloads (package_id) VALUES ($1)
             ON CONFLICT (package_id) DO NOTHING RETURNING id",
        )
        .bind(package)
        .fetch_optional(&mut *transaction)
        .await?;
        announce(&mut transaction, package).await?;
        transaction.commit().await?;
        Ok(id.map(DownloadId))
    }

    /// Returns false if another server has started again.
    pub async fn renew_download(&self, id: DownloadId) -> Result<bool, sqlx::Error> {
        let renewed = query("UPDATE kept_downloads SET renewed_at = now() WHERE id = $1")
            .bind(id.0)
            .execute(self.pool())
            .await?;
        Ok(renewed.rows_affected() == 1)
    }

    /// Adds the chunks that come next. Returns false if another server has started again.
    pub async fn add_download_chunks(
        &self,
        id: DownloadId,
        position: usize,
        chunks: &[ChunkId],
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let Some(package) = lock(&mut transaction, id).await? else {
            return Ok(false);
        };
        query(
            "INSERT INTO download_chunks (download_id, position, chunk_id)
             SELECT $1, $2 + place - 1, chunk
             FROM unnest($3::uuid[]) WITH ORDINALITY AS list (chunk, place)",
        )
        .bind(id.0)
        .bind(position.cast_signed() as i64)
        .bind(chunks.iter().map(|chunk| chunk.0).collect::<Vec<_>>())
        .execute(&mut *transaction)
        .await?;
        announce(&mut transaction, package).await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Returns false if another server has started again.
    pub async fn finish_download(
        &self,
        id: DownloadId,
        object: ObjectId,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let Some(package) = lock(&mut transaction, id).await? else {
            return Ok(false);
        };
        query("UPDATE kept_packages SET object_id = $2, last_needed_at = now() WHERE id = $1")
            .bind(package)
            .bind(object.0)
            .execute(&mut *transaction)
            .await?;
        query("DELETE FROM kept_downloads WHERE id = $1")
            .bind(id.0)
            .execute(&mut *transaction)
            .await?;
        announce(&mut transaction, package).await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Forgets the package too, so that whoever waits for it gets it elsewhere.
    pub async fn fail_download(&self, id: DownloadId) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        if let Some(package) = lock(&mut transaction, id).await? {
            query("DELETE FROM kept_packages WHERE id = $1")
                .bind(package)
                .execute(&mut *transaction)
                .await?;
            announce(&mut transaction, package).await?;
        }
        transaction.commit().await
    }

    /// Takes one connection for as long as it is used.
    pub async fn download_changes(&self) -> Result<DownloadChanges, sqlx::Error> {
        let mut listener = PgListener::connect_with(self.pool()).await?;
        listener.listen(CHANNEL).await?;
        Ok(DownloadChanges(listener))
    }
}

/// Locks the package before the download, as `begin_download` does, so that none of them wait for
/// each other. Returns nothing if the download is gone.
async fn lock(connection: &mut PgConnection, id: DownloadId) -> Result<Option<Uuid>, sqlx::Error> {
    let package: Option<Uuid> = query_scalar(
        "SELECT id FROM kept_packages
         WHERE id = (SELECT package_id FROM kept_downloads WHERE id = $1) FOR UPDATE",
    )
    .bind(id.0)
    .fetch_optional(&mut *connection)
    .await?;
    if package.is_none() {
        return Ok(None);
    }
    query_scalar("SELECT package_id FROM kept_downloads WHERE id = $1 FOR UPDATE")
        .bind(id.0)
        .fetch_optional(connection)
        .await
}

async fn announce(connection: &mut PgConnection, package: Uuid) -> Result<(), sqlx::Error> {
    query("SELECT pg_notify($1, $2)")
        .bind(CHANNEL)
        .bind(package.to_string())
        .execute(connection)
        .await?;
    Ok(())
}

/// Packages whose downloads got further, on this server or another one.
pub struct DownloadChanges(PgListener);

impl DownloadChanges {
    /// Nothing if some were missed, so all of them may have changed.
    pub async fn next(&mut self) -> Result<Option<Uuid>, sqlx::Error> {
        let notification = self.0.try_recv().await?;
        Ok(notification.and_then(|notification| notification.payload().parse().ok()))
    }
}
