use std::collections::HashSet;

use async_compression::tokio::write::ZstdEncoder;
use bytes::Bytes;
use futures::Stream;
use nixsmith_core::{Derivation, DerivationStream, StorePath};
use nixsmith_store::{BundleId, Database, ObjectStorage, SaveDerivationsError, ScopeId};
use tokio::io::AsyncWriteExt;

use crate::ReceiveDerivationsError;
use crate::derivation_upload::DerivationUpload;

/// How many paths are looked up at once.
const CHECK_PATHS: usize = 1000;

/// Stores a compressed stream of `.drv` files in S3, for the pods that build them. A readable
/// scope has to know every one of them already.
pub async fn receive_bundle<E>(
    database: &Database,
    storage: &ObjectStorage,
    scope: ScopeId,
    readable: &[ScopeId],
    body: impl Stream<Item = Result<Bytes, E>> + Send,
) -> Result<(), ReceiveDerivationsError>
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let bundle = database.begin_bundle().await;
    let bundle = bundle.map_err(SaveDerivationsError::Database)?;
    let upload = DerivationUpload::new(body);
    let paths = write(database, storage, bundle, readable, upload).await?;
    let paths: Vec<StorePath> = paths.into_iter().collect();
    let finished = database.finish_bundle(scope, bundle, &paths).await;
    finished.map_err(SaveDerivationsError::Database)?;
    Ok(())
}

/// Compresses the files again, so that nothing but checked files is in S3.
///
/// Also checks the paths while they arrive. So however long the upload is, no more of them are in
/// memory than the server knows.
async fn write(
    database: &Database,
    storage: &ObjectStorage,
    bundle: BundleId,
    readable: &[ScopeId],
    mut upload: DerivationUpload<'_>,
) -> Result<HashSet<StorePath>, ReceiveDerivationsError> {
    let mut file = ZstdEncoder::new(storage.write_bundle(bundle));
    let result = async {
        let mut paths = HashSet::new();
        let mut unchecked = Vec::new();
        let mut plain = Vec::new();
        while let Some(files) = upload.next().await? {
            for (path, contents) in files {
                if let Err(source) = Derivation::read(&path, &contents) {
                    return Err(ReceiveDerivationsError::Invalid { path, source });
                }
                DerivationStream::write(&path, &contents, &mut plain)?;
                if !paths.insert(path.clone()) {
                    return Err(ReceiveDerivationsError::Repeated(path));
                }
                unchecked.push(path);
            }
            if unchecked.len() >= CHECK_PATHS {
                check_known(database, readable, &unchecked).await?;
                unchecked.clear();
            }
            let written = file.write_all(&plain).await;
            written.map_err(ReceiveDerivationsError::Storage)?;
            plain.clear();
        }
        check_known(database, readable, &unchecked).await?;
        let finished = file.shutdown().await;
        finished.map_err(ReceiveDerivationsError::Storage)?;
        Ok(paths)
    }
    .await;
    if result.is_err() {
        // Clean-up removes what is left if this fails too.
        file.get_mut().abort().await.ok();
    }
    result
}

async fn check_known(
    database: &Database,
    readable: &[ScopeId],
    paths: &[StorePath],
) -> Result<(), SaveDerivationsError> {
    let unknown = database.missing_derivations(readable, paths).await?;
    match unknown.into_iter().next() {
        Some(path) => Err(SaveDerivationsError::MissingInput(path)),
        None => Ok(()),
    }
}
