use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use nixsmith_core::{CacheName, Retention};
use nixsmith_store::{Database, DeleteError, ObjectStorage, StoredContents};
use tokio::task::spawn_blocking;

use super::plan::{CleanupPlan, plan};

/// How many paths are removed at once. Whoever wants to use one of them waits for that long.
const BATCH: usize = 500;
/// How often to start again because a path was used that was about to go.
const MAX_ROUNDS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupLimits {
    /// A cache without limits keeps everything, except what closed pull requests left behind.
    pub caches: HashMap<CacheName, Retention>,
    pub log_age: Duration,
    /// Of builds and pushes in the history.
    pub build_age: Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub builds: u64,
    pub paths: u64,
    /// In S3, without logs and recipes.
    pub bytes: u64,
}

/// Removes what is too old or too much. Safe while builds and pushes run, and to stop at any point.
pub async fn clean_up(
    database: &Database,
    storage: &ObjectStorage,
    limits: &CleanupLimits,
) -> Result<Cleaned, DeleteError> {
    let mut cleaned = Cleaned::default();
    // The history first, since it decides what else is of interest.
    database.delete_old_logs(storage, limits.log_age).await?;
    database.delete_unused_log_files(storage).await?;
    database.delete_old_pushes(limits.build_age).await?;
    cleaned.builds = database.delete_old_builds(limits.build_age).await?;
    database.forget_closed_pull_requests().await?;
    database.delete_old_statuses().await?;
    database.delete_old_derivations().await?;
    database.delete_old_answers().await?;

    let caches = Arc::new(limits.caches.clone());
    for _ in 0..MAX_ROUNDS {
        let contents = database.stored_contents().await?;
        let plan = decide(contents, caches.clone()).await?;
        if remove(database, &plan, &mut cleaned).await? {
            break;
        }
    }
    database.delete_unused_objects().await?;
    cleaned.bytes = database.delete_unused_chunks(storage).await?;
    database.delete_unused_bundles(storage).await?;
    Ok(cleaned)
}

/// Takes seconds for a large cache, so other work goes on meanwhile.
async fn decide(
    contents: StoredContents,
    limits: Arc<HashMap<CacheName, Retention>>,
) -> Result<CleanupPlan, DeleteError> {
    let plan = spawn_blocking(move || plan(&contents, &limits)).await;
    plan.map_err(|error| nixsmith_store::Error::Io(io::Error::other(error)).into())
}

/// Returns false if a new plan is needed.
async fn remove(
    database: &Database,
    plan: &CleanupPlan,
    cleaned: &mut Cleaned,
) -> Result<bool, DeleteError> {
    for paths in plan.remove.chunks(BATCH) {
        if !database.remove_paths(paths).await? {
            return Ok(false);
        }
        cleaned.paths += paths.len() as u64;
    }
    for paths in plan.forget.chunks(BATCH) {
        database.forget_paths(paths).await?;
    }
    Ok(true)
}
