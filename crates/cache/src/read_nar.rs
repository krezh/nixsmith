use bytes::Bytes;
use futures::{Stream, StreamExt, stream};
use nixsmith_store::{ChunkId, ObjectStorage, StorageError};

/// How many chunks are fetched ahead of the client.
const CHUNKS_AHEAD: usize = 4;

/// The chunks one after another, which together are one valid zstd file.
pub fn read_nar(
    storage: ObjectStorage,
    chunks: Vec<ChunkId>,
) -> impl Stream<Item = Result<Bytes, StorageError>> + Send + 'static {
    stream::iter(chunks)
        .map(move |chunk| {
            let storage = storage.clone();
            async move { storage.read_chunk(chunk).await }
        })
        .buffered(CHUNKS_AHEAD)
}
