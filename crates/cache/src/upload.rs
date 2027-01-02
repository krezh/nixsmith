use std::io;

use async_compression::tokio::bufread::ZstdDecoder;
use bytes::Bytes;
use fastcdc::v2020::AsyncStreamCDC;
use futures::{Stream, TryStreamExt};
use nixsmith_core::{Sha256Hash, UploadedNar};
use nixsmith_store::{ChunkId, Database, Measured, ObjectStorage, StorageError};
use sha2::{Digest, Sha256};
use tokio::io::AsyncRead;
use tokio::task::spawn_blocking;
use tokio_util::io::StreamReader;

use crate::file_contents::FileContents;

/// The average size of a chunk. Measured with 6 GB of rebuilt packages: 64 KiB saves only one
/// percent more, and makes twelve times as many files.
const AVERAGE_CHUNK: usize = 1024 * 1024;
const MIN_CHUNK: usize = AVERAGE_CHUNK / 4;
const MAX_CHUNK: usize = AVERAGE_CHUNK * 4;
/// How many chunks of one NAR are compressed and written at the same time.
const PARALLEL_CHUNKS: usize = 4;
const COMPRESSION_LEVEL: i32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("the upload was interrupted or is not a complete zstd file")]
    Read(#[source] io::Error),
    #[error("could not compress a chunk")]
    Compress(#[source] io::Error),
    #[error("could not write to S3")]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}

/// Stores a NAR that was compressed with zstd. No cache shows it until it is published.
///
/// It is cut into chunks where its contents say so, and a chunk that is stored already is used
/// again. The hashes and sizes come from the contents, never from the client.
pub async fn receive_nar<E>(
    database: &Database,
    storage: &ObjectStorage,
    body: impl Stream<Item = Result<Bytes, E>> + Send + Unpin,
) -> Result<UploadedNar, UploadError>
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let body = StreamReader::new(body.map_err(io::Error::other));
    let nar = ZstdDecoder::new(body);
    let mut meter = NarMeter::default();
    let mut chunker = chunker(nar);
    let chunks: Vec<ChunkId> = store_chunks(database, storage, &mut chunker, &mut meter)
        .try_collect()
        .await?;
    let measured = meter.finish();
    if measured.nar_size == 0 {
        return Err(UploadError::Read(io::ErrorKind::UnexpectedEof.into()));
    }
    let object = database.add_object(&measured, &chunks).await?;
    Ok(UploadedNar {
        object,
        nar_hash: measured.nar_hash,
        nar_size: measured.nar_size,
    })
}

pub(crate) fn chunker<R: AsyncRead + Unpin>(nar: R) -> AsyncStreamCDC<R> {
    AsyncStreamCDC::new(nar, MIN_CHUNK, AVERAGE_CHUNK, MAX_CHUNK)
}

/// The chunks of a NAR in their order, each once it is stored.
pub(crate) fn store_chunks<'a, R: AsyncRead + Unpin + Send>(
    database: &'a Database,
    storage: &'a ObjectStorage,
    chunker: &'a mut AsyncStreamCDC<R>,
    meter: &'a mut NarMeter,
) -> impl Stream<Item = Result<ChunkId, UploadError>> + Send + 'a {
    chunker
        .as_stream()
        .map_err(|error| UploadError::Read(error.into()))
        .inspect_ok(|chunk| meter.add(&chunk.data))
        .map_ok(move |chunk| store(database, storage, chunk.data))
        .try_buffered(PARALLEL_CHUNKS)
}

async fn store(
    database: &Database,
    storage: &ObjectStorage,
    contents: Vec<u8>,
) -> Result<ChunkId, UploadError> {
    let (contents, hash) = blocking(move || {
        let hash = Sha256Hash(Sha256::digest(&contents).into());
        Ok((contents, hash))
    })
    .await?;
    if let Some(existing) = database.find_chunk(hash).await? {
        return Ok(existing);
    }
    let file = blocking(move || zstd::bulk::compress(&contents, COMPRESSION_LEVEL)).await?;
    let file_size = file.len() as u64;
    let id = database.begin_chunk().await?;
    storage.write_chunk(id, file.into()).await?;
    let used = database.finish_chunk(id, hash, file_size).await?;
    if used != id {
        storage.delete_chunk(id).await?;
        database.forget_chunk(id).await?;
    }
    Ok(used)
}

/// Keeps work that takes milliseconds away from the threads that answer requests.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, UploadError> {
    let result = spawn_blocking(work).await.map_err(io::Error::other);
    result.flatten().map_err(UploadError::Compress)
}

#[derive(Default)]
pub(crate) struct NarMeter {
    hash: Sha256,
    size: u64,
    contents: FileContents,
}

impl NarMeter {
    fn add(&mut self, bytes: &[u8]) {
        self.hash.update(bytes);
        self.size += bytes.len() as u64;
        self.contents.add(bytes);
    }

    pub(crate) fn finish(self) -> Measured {
        Measured {
            nar_hash: Sha256Hash(self.hash.finalize().into()),
            nar_size: self.size,
            contents_hash: self.contents.finish(),
        }
    }
}
