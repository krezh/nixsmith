use std::collections::{HashMap, HashSet};
use std::io;

use async_compression::tokio::write::ZstdEncoder;
use nixsmith_core::{DerivationStream, StorePath};
use nixsmith_store::{BundleId, Database, ObjectStorage, ScopeId, StorageError};
use tokio::io::AsyncWriteExt;

use crate::ReceiveDerivationsError;
use crate::derivation_upload::DerivationUpload;

#[derive(Debug, thiserror::Error)]
pub enum ReadRecipesError {
    #[error("a bundle in S3 is damaged")]
    Bundle(#[from] ReceiveDerivationsError),
    #[error("could not read a bundle from S3")]
    Storage(#[from] StorageError),
    #[error("could not compress the .drv files")]
    Compress(#[from] io::Error),
    #[error("the .drv file {0} is not stored")]
    Missing(StorePath),
    #[error(transparent)]
    Database(#[from] nixsmith_store::Error),
}

/// The `.drv` files of what a step still has to build, as one compressed stream. They were
/// checked when they were uploaded.
pub async fn read_recipes(
    database: &Database,
    storage: &ObjectStorage,
    step: i64,
    readable: &[ScopeId],
) -> Result<Vec<u8>, ReadRecipesError> {
    let mut bundles: HashMap<BundleId, HashSet<StorePath>> = HashMap::new();
    for (bundle, path) in database.step_bundles(step, readable).await? {
        bundles.entry(bundle).or_default().insert(path);
    }
    let mut compressed = ZstdEncoder::new(Vec::new());
    for (bundle, mut wanted) in bundles {
        let mut files = DerivationUpload::new(storage.read_bundle(bundle).await?);
        while !wanted.is_empty()
            && let Some(files) = files.next().await?
        {
            let mut plain = Vec::new();
            for (path, contents) in files {
                if wanted.remove(&path) {
                    let written = DerivationStream::write(&path, &contents, &mut plain);
                    written.map_err(ReceiveDerivationsError::from)?;
                }
            }
            compressed.write_all(&plain).await?;
        }
        if let Some(path) = wanted.into_iter().next() {
            return Err(ReadRecipesError::Missing(path));
        }
    }
    compressed.shutdown().await?;
    Ok(compressed.into_inner())
}
