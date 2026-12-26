use std::collections::HashMap;
use std::env;
use std::time::Duration;

use nixsmith_api::CacheNotes;
use nixsmith_cache::{Cleaned, CleanupLimits, clean_up};
use nixsmith_core::{CacheName, Retention, parse_age, parse_size};
use nixsmith_store::{Change, Database, ObjectStorage};
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, sleep_until};
use tracing::{info, warn};

use crate::repo_checks::{Targets, while_leading};
use crate::wake::{changed, until};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const DEFAULT_LOG_AGE: Duration = Duration::from_secs(90 * DAY.as_secs());
const DEFAULT_BUILD_AGE: Duration = Duration::from_secs(365 * DAY.as_secs());
/// While something is built or pushed, clean-up runs this often. Otherwise once a day, since
/// things also get too old when nothing happens.
const PAUSE: Duration = Duration::from_secs(60 * 60);
const RETRY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, thiserror::Error)]
#[error("{0} has to be a number of hours, days or weeks, such as 30d")]
pub struct InvalidAge(&'static str);

/// How long the history is kept.
#[derive(Clone, Copy, Debug)]
pub struct HistoryAges {
    pub logs: Duration,
    pub builds: Duration,
}

impl HistoryAges {
    pub fn from_env() -> Result<Self, InvalidAge> {
        let read = |name: &'static str, default| match env::var(name) {
            Ok(age) => parse_age(&age).ok_or(InvalidAge(name)),
            Err(_) => Ok(default),
        };
        Ok(Self {
            logs: read("LOG_MAX_AGE", DEFAULT_LOG_AGE)?,
            builds: read("BUILD_MAX_AGE", DEFAULT_BUILD_AGE)?,
        })
    }
}

/// What the cleaner reacts to.
pub struct Signals {
    /// Nothing while another replica leads.
    pub targets: watch::Receiver<Option<Targets>>,
    pub caches: watch::Receiver<CacheNotes>,
    pub changes: broadcast::Receiver<Change>,
}

/// Cleans up while this replica leads.
pub async fn run(
    database: &Database,
    storage: &ObjectStorage,
    ages: HistoryAges,
    mut signals: Signals,
) {
    loop {
        let leads = signals.targets.borrow_and_update().is_some();
        let caches = limits(&signals.caches.borrow_and_update());
        let mut retry = None;
        if leads {
            let limits = CleanupLimits {
                caches: caches.clone(),
                log_age: ages.logs,
                build_age: ages.builds,
            };
            let cleaned = clean_up(database, storage, &limits);
            let Some(cleaned) = while_leading(&signals.targets, cleaned).await else {
                continue;
            };
            match cleaned {
                Ok(cleaned) => report(cleaned),
                Err(error) => {
                    let error = &error as &dyn std::error::Error;
                    warn!(error, "could not clean up, retrying");
                    retry = Some(Instant::now() + RETRY);
                }
            }
        }
        let ended = Instant::now();
        let is_due = async {
            sleep_until(ended + PAUSE).await;
            let matters = |change| matches!(change, Change::Builds | Change::Pushes);
            tokio::select! {
                () = changed(&mut signals.changes, matters) => {}
                () = sleep_until(ended + DAY) => {}
            }
        };
        tokio::pin!(is_due);
        loop {
            tokio::select! {
                () = &mut is_due, if leads => break,
                () = until(retry) => break,
                result = signals.targets.wait_for(|targets| targets.is_some() != leads) => {
                    if result.is_err() {
                        return;
                    }
                    break;
                }
                // New limits apply at once.
                result = signals.caches.changed() => {
                    if result.is_err() {
                        return;
                    }
                    if limits(&signals.caches.borrow_and_update()) != caches {
                        break;
                    }
                }
            }
        }
    }
}

fn limits(caches: &CacheNotes) -> HashMap<CacheName, Retention> {
    let limits = caches.iter().map(|(name, note)| {
        let retention = Retention {
            max_age: note.max_age.as_deref().and_then(parse_age),
            max_size: note.max_size.as_deref().and_then(parse_size),
        };
        (name.clone(), retention)
    });
    limits.collect()
}

fn report(cleaned: Cleaned) {
    let Cleaned {
        builds,
        paths,
        bytes,
    } = cleaned;
    if cleaned != Cleaned::default() {
        info!(builds, paths, bytes, "cleaned up");
    }
}
