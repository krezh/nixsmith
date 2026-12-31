use std::future::pending;
use std::panic::resume_unwind;
use std::time::Duration;

use nixsmith_store::{Database, Leadership, ObjectStorage};
use tokio::task::JoinSet;
use tokio::time::sleep;
use tracing::{info, warn};

use crate::storage_check::check_until_done;
use crate::wake::RETRY;

const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// Whether this replica runs the controllers, or waits until it may.
pub struct Role {
    database: Database,
    storage: ObjectStorage,
    state: State,
}

enum State {
    /// A task of its own, since it holds connections to the database that others need while nobody
    /// waits for it. Dropping this stops it.
    Waiting(JoinSet<Leadership>),
    Leading(Leadership),
}

impl Role {
    pub fn new(database: &Database, storage: &ObjectStorage) -> Self {
        let mut task = JoinSet::new();
        task.spawn(lead(database.clone(), storage.clone()));
        Self {
            database: database.clone(),
            storage: storage.clone(),
            state: State::Waiting(task),
        }
    }

    pub fn leads(&self) -> bool {
        matches!(self.state, State::Leading(_))
    }

    /// Ends when this replica starts or stops leading.
    pub async fn changed(&mut self) {
        match &mut self.state {
            State::Waiting(task) => {
                let Some(ended) = task.join_next().await else {
                    return pending().await;
                };
                let leadership = ended.unwrap_or_else(|error| resume_unwind(error.into_panic()));
                self.state = State::Leading(leadership);
                info!("this replica now runs the controllers");
            }
            State::Leading(leadership) => {
                leadership.lost().await;
                self.stop();
            }
        }
    }

    /// Asks the database, in case the news of a lost connection has not arrived yet. Returns
    /// whether this replica leads.
    pub async fn check(&mut self) -> bool {
        let State::Leading(leadership) = &mut self.state else {
            return false;
        };
        let is_held = leadership.check().await.is_ok();
        if !is_held {
            self.stop();
        }
        is_held
    }

    fn stop(&mut self) {
        warn!("this replica no longer runs the controllers");
        *self = Self::new(&self.database, &self.storage);
    }
}

/// Nobody plans builds or cleans up until the files are checked, since both rely on them.
async fn lead(database: Database, storage: ObjectStorage) -> Leadership {
    loop {
        match database.lead(LONGEST_WAIT).await {
            Ok(mut leadership) => {
                let is_checked = tokio::select! {
                    () = check_until_done(&database, &storage) => true,
                    () = leadership.lost() => false,
                };
                if is_checked {
                    return leadership;
                }
                warn!("the connection to the database was lost, retrying");
            }
            Err(error) => warn!(%error, "the database did not answer, retrying"),
        }
        sleep(RETRY).await;
    }
}

#[cfg(test)]
#[path = "role_test.rs"]
mod tests;
