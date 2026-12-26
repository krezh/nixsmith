use std::sync::Arc;
use std::time::SystemTime;

use bytes::Bytes;
use futures::{Stream, StreamExt, stream};
use object_store::aws::AmazonS3Builder;
use object_store::buffered::BufWriter;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use uuid::Uuid;

use crate::{BundleId, ChunkId, LogKey};

/// Files up to this size are written with one request, so that nothing is left behind if the server
/// stops in the middle. S3 keeps the parts of larger ones, where clean-up cannot see them.
const WHOLE_FILE: usize = 64 * 1024 * 1024;

/// The folders in the bucket.
const CHUNKS: &str = "chunks";
const BUNDLES: &str = "derivations";
/// The database makes the names of the files in it.
const LOGS: &str = "logs";

/// The files in S3.
#[derive(Clone, Debug)]
pub struct ObjectStorage {
    inner: Arc<dyn ObjectStore>,
}

impl ObjectStorage {
    pub fn new(inner: Arc<dyn ObjectStore>) -> Self {
        Self { inner }
    }

    /// Uses the same environment variables as other S3 clients, and `AWS_BUCKET`.
    pub fn from_env() -> Result<Self, object_store::Error> {
        Ok(Self::new(Arc::new(AmazonS3Builder::from_env().build()?)))
    }

    pub async fn write_chunk(&self, id: ChunkId, file: Bytes) -> Result<(), object_store::Error> {
        self.inner.put(&chunk_key(id), file.into()).await?;
        Ok(())
    }

    pub async fn read_chunk(&self, id: ChunkId) -> Result<Bytes, object_store::Error> {
        self.inner.get(&chunk_key(id)).await?.bytes().await
    }

    pub async fn delete_chunk(&self, id: ChunkId) -> Result<(), object_store::Error> {
        self.inner.delete(&chunk_key(id)).await
    }

    pub async fn delete_chunks(&self, ids: &[ChunkId]) -> Result<(), object_store::Error> {
        self.delete(ids.iter().map(|id| chunk_key(*id))).await
    }

    pub async fn delete_bundles(&self, ids: &[BundleId]) -> Result<(), object_store::Error> {
        self.delete(ids.iter().map(|id| bundle_key(*id))).await
    }

    pub async fn delete_logs(&self, keys: &[LogKey]) -> Result<(), object_store::Error> {
        let keys = keys.iter().map(|key| Path::from(key.0.as_str()));
        self.delete(keys).await
    }

    /// Files that do not exist are fine, so this can be repeated.
    async fn delete(&self, keys: impl Iterator<Item = Path>) -> Result<(), object_store::Error> {
        let keys: Vec<_> = keys.map(Ok).collect();
        let mut results = self.inner.delete_stream(stream::iter(keys).boxed());
        while let Some(result) = results.next().await {
            match result {
                Ok(_) | Err(object_store::Error::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub async fn read_bundle(
        &self,
        id: BundleId,
    ) -> Result<impl Stream<Item = Result<Bytes, object_store::Error>> + use<>, object_store::Error>
    {
        Ok(self.inner.get(&bundle_key(id)).await?.into_stream())
    }

    /// The file exists once the writer is shut down without an error, and not before.
    pub fn write_bundle(&self, id: BundleId) -> BufWriter {
        BufWriter::with_capacity(self.inner.clone(), bundle_key(id), WHOLE_FILE)
    }

    pub async fn read_log(
        &self,
        key: &LogKey,
    ) -> Result<impl Stream<Item = Result<Bytes, object_store::Error>> + use<>, object_store::Error>
    {
        let key = Path::from(key.0.as_str());
        Ok(self.inner.get(&key).await?.into_stream())
    }

    /// As with bundles, the file exists once the writer is shut down.
    pub fn write_log(&self, key: &LogKey) -> BufWriter {
        BufWriter::with_capacity(self.inner.clone(), Path::from(key.0.as_str()), WHOLE_FILE)
    }

    /// The chunks whose ids start with this byte.
    pub async fn chunk_files(
        &self,
        first_byte: u8,
    ) -> Result<Vec<FoundFile<ChunkId>>, object_store::Error> {
        let folder = format!("{CHUNKS}/{first_byte:02x}");
        self.files(&folder, |key| Some(ChunkId(file_id(key)?)))
            .await
    }

    pub async fn bundle_files(&self) -> Result<Vec<FoundFile<BundleId>>, object_store::Error> {
        self.files(BUNDLES, |key| Some(BundleId(file_id(key)?)))
            .await
    }

    pub async fn log_files(&self) -> Result<Vec<FoundFile<LogKey>>, object_store::Error> {
        self.files(LOGS, |key| Some(LogKey(key.to_string()))).await
    }

    /// Whether there is any file in one of Nixsmith's folders.
    pub async fn has_files(&self) -> Result<bool, object_store::Error> {
        for folder in [CHUNKS, BUNDLES, LOGS] {
            let mut files = self.inner.list(Some(&Path::from(folder)));
            if files.next().await.transpose()?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Leaves out what does not have the name of such a file.
    async fn files<T>(
        &self,
        folder: &str,
        id: impl Fn(&Path) -> Option<T>,
    ) -> Result<Vec<FoundFile<T>>, object_store::Error> {
        let mut files = self.inner.list(Some(&Path::from(folder)));
        let mut found = Vec::new();
        while let Some(file) = files.next().await.transpose()? {
            if let Some(id) = id(&file.location) {
                found.push(FoundFile {
                    id,
                    written: file.last_modified.into(),
                });
            }
        }
        Ok(found)
    }
}

/// A file as S3 lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundFile<T> {
    pub id: T,
    pub written: SystemTime,
}

fn file_id(key: &Path) -> Option<Uuid> {
    key.filename()?.strip_suffix(".zst")?.parse().ok()
}

fn chunk_key(id: ChunkId) -> Path {
    let id = id.0.simple().to_string();
    Path::from(format!("{CHUNKS}/{}/{id}.zst", &id[..2]))
}

fn bundle_key(id: BundleId) -> Path {
    Path::from(format!("{BUNDLES}/{}.zst", id.0.simple()))
}
