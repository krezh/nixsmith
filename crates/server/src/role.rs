use futures::FutureExt;
use futures::future::BoxFuture;
use nixsmith_store::{Database, Leadership, ObjectStorage};
use tokio::time::sleep;
use tracing::{info, warn};

use crate::storage_check::check_until_done;
use crate::wake::RETRY;

/// Whether this replica runs the controllers, or waits until it may.
pub struct Role {
    database: Database,
    storage: ObjectStorage,
    state: State,
}

enum State {
    Waiting(BoxFuture<'static, Leadership>),
    Leading(Leadership),
}

impl Role {
    pub fn new(database: &Database, storage: &ObjectStorage) -> Self {
        Self {
            database: database.clone(),
            storage: storage.clone(),
            state: State::Waiting(lead(database.clone(), storage.clone()).boxed()),
        }
    }

    pub fn leads(&self) -> bool {
        matches!(self.state, State::Leading(_))
    }

    /// Ends when this replica starts or stops leading.
    pub async fn changed(&mut self) {
        match &mut self.state {
            State::Waiting(leadership) => {
                self.state = State::Leading(leadership.await);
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
        match database.lead().await {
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
