use nixsmith_cache::{StorageCheck, check_storage};
use nixsmith_store::{Database, ObjectStorage};
use tokio::time::sleep;
use tracing::{info, warn};

use crate::wake::RETRY;

/// Makes the database fit the files in S3. Does not end before that worked.
pub async fn check_until_done(database: &Database, storage: &ObjectStorage) {
    loop {
        match check_storage(database, storage).await {
            Ok(check) => return report(&check),
            Err(error) => {
                let error = &error as &dyn std::error::Error;
                warn!(error, "could not check the files in S3, retrying");
            }
        }
        sleep(RETRY).await;
    }
}

fn report(check: &StorageCheck) {
    let StorageCheck {
        lost,
        repaired,
        leftovers,
    } = check;
    let missing = lost.chunks.len() + lost.bundles.len() + lost.logs.len();
    if missing == 0 {
        info!(leftovers, "every file that the database needs is in S3");
        return;
    }
    let (paths, builds) = (repaired.paths, repaired.builds.len());
    warn!(
        missing,
        paths, builds, leftovers, "files are missing in S3, removed paths and started builds again"
    );
    for push in &repaired.pushes {
        let (cache, path) = (&push.cache.0, push.path.as_str());
        warn!(cache, path, "a pushed path is lost, push it again");
    }
}
