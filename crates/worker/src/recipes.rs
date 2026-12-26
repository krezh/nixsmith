use std::collections::HashMap;
use std::io;

use async_compression::tokio::write::ZstdDecoder;
use nixsmith_core::{DerivationStream, StorePath, StreamError};
use tokio::io::AsyncWriteExt;

use crate::{Server, ServerError};

#[derive(Debug, thiserror::Error)]
pub enum RecipesError {
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error("the .drv files are damaged")]
    Unpack(#[from] io::Error),
    #[error(transparent)]
    Stream(#[from] StreamError),
}

/// The contents of the `.drv` files that this builder needs.
pub async fn download_recipes(
    server: &Server,
) -> Result<HashMap<StorePath, Vec<u8>>, RecipesError> {
    let compressed = server.step_recipes().await?;
    let mut decoder = ZstdDecoder::new(Vec::new());
    decoder.write_all(&compressed).await?;
    decoder.shutdown().await?;
    let mut stream = DerivationStream::default();
    let recipes = stream.read(&decoder.into_inner())?;
    stream.finish()?;
    Ok(recipes.into_iter().collect())
}
