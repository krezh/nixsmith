use nixsmith_logs::archive;
use nixsmith_store::{Change, Database, ObjectStorage};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::warn;

use crate::repo_checks::{Targets, while_leading};
use crate::wake::{RETRY, changed, until};

/// Moves finished logs to S3. Works only while this replica leads, which the targets tell.
pub async fn run(
    database: &Database,
    storage: &ObjectStorage,
    mut targets: watch::Receiver<Option<Targets>>,
    mut changes: broadcast::Receiver<Change>,
) {
    loop {
        let leads = targets.borrow_and_update().is_some();
        let mut next = None;
        if leads && let Some(Err(error)) = while_leading(&targets, archive(database, storage)).await
        {
            let error = &error as &dyn std::error::Error;
            warn!(error, "could not move logs to S3, retrying");
            next = Some(Instant::now() + RETRY);
        }
        tokio::select! {
            result = targets.changed() => if result.is_err() {
                return;
            },
            () = changed(&mut changes, |change| change == Change::Builds) => {}
            () = until(next) => {}
        }
    }
}
