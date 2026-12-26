use std::collections::HashSet;
use std::io;

use async_compression::tokio::write::ZstdEncoder;
use nixsmith_client::{LocalStoreError, ServerError, closure, upload_closure};
use nixsmith_core::{DerivationStream, StorePath, StreamError};
use tokio::io::AsyncWriteExt;

use crate::Server;

/// How much one request sends before compression, so that a failed one repeats little.
const REQUEST_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    LocalStore(#[from] LocalStoreError),
    #[error("could not read the Nix store")]
    Read(#[from] io::Error),
    #[error(transparent)]
    Stream(#[from] StreamError),
    #[error(transparent)]
    Upload(#[from] nixsmith_client::UploadError),
}

/// Tells the server about those of the derivations that it does not know. Each one has to come
/// after what it needs. Returns how many were missing.
pub async fn upload_derivations(
    server: &Server,
    paths: &[StorePath],
) -> Result<usize, UploadError> {
    let missing = server.missing_derivations(paths).await?;
    let missing: HashSet<StorePath> = missing.into_iter().collect();
    let new = paths.iter().filter(|path| missing.contains(path));
    send_derivations(server, "derivations", new).await?;
    Ok(missing.len())
}

/// Uploads the `.drv` files that builder pods will need. The server has to know them already.
pub async fn upload_derivation_files(
    server: &Server,
    paths: &[StorePath],
) -> Result<(), UploadError> {
    send_derivations(server, "derivations/files", paths.iter()).await
}

async fn send_derivations(
    server: &Server,
    endpoint: &str,
    paths: impl Iterator<Item = &StorePath>,
) -> Result<(), UploadError> {
    let mut plain = Vec::new();
    for path in paths {
        let contents = tokio::fs::read(path.full()).await?;
        DerivationStream::write(path, &contents, &mut plain)?;
        if plain.len() >= REQUEST_BYTES {
            let compressed = compress(&plain).await?;
            server.put_derivations(endpoint, compressed).await?;
            plain.clear();
        }
    }
    if !plain.is_empty() {
        let compressed = compress(&plain).await?;
        server.put_derivations(endpoint, compressed).await?;
    }
    Ok(())
}

async fn compress(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = ZstdEncoder::new(Vec::new());
    encoder.write_all(bytes).await?;
    encoder.shutdown().await?;
    Ok(encoder.into_inner())
}

/// Uploads the paths and everything they refer to, except what is in a cache already. Returns
/// how many were missing.
pub async fn upload_paths(server: &Server, paths: &[StorePath]) -> Result<usize, UploadError> {
    upload(server, paths, &[]).await
}

/// Uploads what a derivation gave. Always all of it, because an upstream cache that got it in
/// the meantime does not count as a result.
pub async fn upload_outputs(server: &Server, outputs: &[StorePath]) -> Result<(), UploadError> {
    upload(server, outputs, outputs).await.map(drop)
}

async fn upload(
    server: &Server,
    paths: &[StorePath],
    always: &[StorePath],
) -> Result<usize, UploadError> {
    let mut closure = closure(paths).await?;
    let names: Vec<StorePath> = closure.iter().map(|(path, _)| path.clone()).collect();
    let mut missing: HashSet<StorePath> = server.missing_paths(&names).await?.into_iter().collect();
    missing.extend(always.iter().cloned());
    closure.retain(|(path, _)| missing.contains(path));
    upload_closure(&server.connection, closure, |_| {}).await?;
    Ok(missing.len())
}
