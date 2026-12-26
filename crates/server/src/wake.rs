use std::future::pending;
use std::time::Duration;

use nixsmith_store::Change;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, sleep, sleep_until};

/// What arrives together is handled together.
pub const SETTLE: Duration = Duration::from_millis(200);
/// How long to wait after an error.
pub const RETRY: Duration = Duration::from_secs(5);

/// Waits for a change that `matters`, and for those that follow at once. Read everything again
/// after this.
pub async fn changed(changes: &mut Receiver<Change>, matters: impl Fn(Change) -> bool) {
    loop {
        match changes.recv().await {
            Ok(change) if change == Change::Unknown || matters(change) => break,
            Err(RecvError::Lagged(_)) => break,
            Ok(_) => {}
            Err(RecvError::Closed) => pending().await,
        }
    }
    sleep(SETTLE).await;
    *changes = changes.resubscribe();
}

/// Without a time, this never ends.
pub async fn until(time: Option<Instant>) {
    match time {
        Some(time) => sleep_until(time).await,
        None => pending().await,
    }
}
