use std::io;
use std::pin::Pin;

use async_compression::tokio::bufread::ZstdDecoder;
use bytes::Bytes;
use futures::{Stream, TryStreamExt};
use nixsmith_core::{DerivationError, DerivationStream, OutputPathError, StorePath, StreamError};
use nixsmith_store::SaveDerivationsError;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::io::StreamReader;

#[derive(Debug, thiserror::Error)]
pub enum ReceiveDerivationsError {
    #[error("the upload was interrupted or is not a zstd file")]
    Read(#[from] io::Error),
    #[error(transparent)]
    Stream(#[from] StreamError),
    #[error("{path} cannot be used: {source}")]
    Invalid {
        path: StorePath,
        source: DerivationError,
    },
    #[error("{path} cannot be used: {source}")]
    Outputs {
        path: StorePath,
        source: OutputPathError,
    },
    #[error("{0} is in the upload twice")]
    Repeated(StorePath),
    #[error("could not write to S3")]
    Storage(#[source] io::Error),
    #[error(transparent)]
    Save(#[from] SaveDerivationsError),
}

/// A compressed stream of `.drv` files while it arrives.
pub(crate) struct DerivationUpload<'a> {
    contents: Pin<Box<dyn AsyncRead + Send + 'a>>,
    piece: Vec<u8>,
    stream: DerivationStream,
}

impl<'a> DerivationUpload<'a> {
    pub fn new<E>(body: impl Stream<Item = Result<Bytes, E>> + Send + 'a) -> Self
    where
        E: Into<Box<dyn std::error::Error + Send + Sync>> + 'a,
    {
        let body = StreamReader::new(body.map_err(io::Error::other));
        Self {
            contents: Box::pin(ZstdDecoder::new(body)),
            // Small pieces, since a few bytes can unpack to gigabytes.
            piece: vec![0; 64 * 1024],
            stream: DerivationStream::default(),
        }
    }

    /// Some of the files, or nothing at the end.
    pub async fn next(
        &mut self,
    ) -> Result<Option<Vec<(StorePath, Vec<u8>)>>, ReceiveDerivationsError> {
        let count = self.contents.read(&mut self.piece).await?;
        if count == 0 {
            std::mem::take(&mut self.stream).finish()?;
            return Ok(None);
        }
        Ok(Some(self.stream.read(&self.piece[..count])?))
    }
}
