use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::io;

use futures::{StreamExt, TryStreamExt, stream};
use nixsmith_store::{ChunkId, Database, FoundFile, LostFiles, ObjectStorage, Repaired};
use tokio::task::spawn_blocking;

use crate::cleanup::Graph;

/// How many folders with chunks are listed at once.
const PARALLEL: usize = 16;
/// How many files are added to the database at once.
const BATCH: usize = 10_000;

#[derive(Debug, thiserror::Error)]
pub enum StorageCheckError {
    #[error("the database did not answer")]
    Database(#[from] nixsmith_store::Error),
    #[error("could not list the files in S3")]
    Storage(#[from] nixsmith_store::StorageError),
    #[error(
        "the database is empty, but the bucket has files of Nixsmith. Restore the database that \
         belongs to them, or empty the bucket to start from nothing"
    )]
    EmptyDatabase,
    #[error(
        "the bucket has none of the files that the caches in the database consist of. Use the \
         bucket that belongs to the database, or an empty database to start from nothing"
    )]
    OtherBucket,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageCheck {
    pub lost: LostFiles,
    pub repaired: Repaired,
    /// Files that the database did not know. Clean-up deletes them when they are a week old.
    pub leftovers: u64,
}

/// Fails if either the database or the bucket is empty, and the other one is not. Changes nothing,
/// and also works before the database has a schema.
pub async fn check_that_both_have_files(
    database: &Database,
    storage: &ObjectStorage,
) -> Result<(), StorageCheckError> {
    if !database.knows_files().await? {
        return match storage.has_files().await? {
            // Another replica may have written the first one meanwhile.
            true if !database.knows_files().await? => Err(StorageCheckError::EmptyDatabase),
            _ => Ok(()),
        };
    }
    if database.has_ready_chunks().await? && !storage.has_files().await? {
        return Err(StorageCheckError::OtherBucket);
    }
    Ok(())
}

/// Finds out what the database and S3 do not agree on, and changes the database so that they do.
/// Safe while others upload and download.
pub async fn check_storage(
    database: &Database,
    storage: &ObjectStorage,
) -> Result<StorageCheck, StorageCheckError> {
    check_that_both_have_files(database, storage).await?;
    let mut check = StorageCheck::default();
    let mut folders = stream::iter(0..=u8::MAX)
        .map(|first_byte| async move {
            let known = database.ready_chunks(first_byte).await?;
            let count = known.len();
            let files = storage.chunk_files(first_byte).await?;
            Ok::<_, StorageCheckError>((count, compare(known, files)))
        })
        .buffer_unordered(PARALLEL);
    let (mut known, mut unknown) = (0, Vec::new());
    while let Some((count, (lost, files))) = folders.try_next().await? {
        known += count;
        check.lost.chunks.extend(lost);
        unknown.extend(files);
    }
    // The files in the bucket can be someone else's, so nothing may happen to them.
    if known > 0 && check.lost.chunks.len() == known {
        return Err(StorageCheckError::OtherBucket);
    }
    for files in unknown.chunks(BATCH) {
        check.leftovers += database.add_leftover_chunks(files).await?;
    }

    let known = database.used_bundles().await?;
    let (lost, unknown) = compare(known, storage.bundle_files().await?);
    check.lost.bundles = lost;
    check.leftovers += database.add_leftover_bundles(&unknown).await?;

    let known = database.stored_logs().await?;
    let (lost, unknown) = compare(known, storage.log_files().await?);
    check.lost.logs = lost;
    check.leftovers += database.add_leftover_logs(&unknown).await?;

    if check.lost != LostFiles::default() {
        let broken = broken_paths(database, &check.lost.chunks).await?;
        check.repaired = database.forget_lost_files(&check.lost, &broken).await?;
    }
    Ok(check)
}

/// Returns what is not among the files, and the files that are not known.
fn compare<T: Eq + Hash>(
    mut known: HashSet<T>,
    files: Vec<FoundFile<T>>,
) -> (Vec<T>, Vec<FoundFile<T>>) {
    let files = files.into_iter();
    let unknown = files.filter(|file| !known.remove(&file.id)).collect();
    (known.into_iter().collect(), unknown)
}

/// The stored paths that need one of the chunks, or refer to a path that does.
async fn broken_paths(
    database: &Database,
    chunks: &[ChunkId],
) -> Result<Vec<i64>, StorageCheckError> {
    let lost = database.paths_with_chunks(chunks).await?;
    if lost.is_empty() {
        return Ok(lost);
    }
    let contents = database.stored_contents().await?;
    let broken = spawn_blocking(move || {
        let paths = contents.paths.iter().enumerate();
        let places: HashMap<i64, usize> = paths.map(|(place, path)| (path.id, place)).collect();
        let lost = lost.iter().filter_map(|id| places.get(id).copied());
        let is_broken = Graph::new(&contents).dependents(lost);
        let paths = contents.paths.iter().zip(is_broken);
        paths
            .filter_map(|(path, is_broken)| is_broken.then_some(path.id))
            .collect()
    });
    let broken = broken.await;
    broken.map_err(|error| nixsmith_store::Error::Io(io::Error::other(error)).into())
}
