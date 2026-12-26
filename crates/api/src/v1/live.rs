use std::convert::Infallible;
use std::future::pending;
use std::time::Duration;

use axum::http::HeaderName;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::Stream;
use nixsmith_store::{Change, Database};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::broadcast::{Receiver, Sender};
use tokio::time::{Instant, sleep, sleep_until};
use tracing::warn;

const RECONNECT: Duration = Duration::from_secs(1);
/// Browsers connect again by themselves, and then it is checked again what they may see.
const MAX_AGE: Duration = Duration::from_secs(15 * 60);

/// Tells every open page what changed, also in other replicas. Never ends.
pub async fn pass_on_changes(database: &Database, changes: &Sender<Change>) {
    loop {
        if let Err(error) = listen(database, changes).await {
            warn!(%error, "cannot follow changes in the database, retrying");
        }
        sleep(RECONNECT).await;
    }
}

async fn listen(database: &Database, sender: &Sender<Change>) -> Result<(), nixsmith_store::Error> {
    let mut changes = database.changes().await?;
    // Whatever happened before this was missed.
    sender.send(Change::Unknown).ok();
    loop {
        // Fails when nobody is looking.
        sender.send(changes.next().await?).ok();
    }
}

/// Waits for changes, for one page.
pub struct Follower {
    changes: Receiver<Change>,
    end: Instant,
}

impl Follower {
    /// Everything that is read after this and changes later is noticed.
    pub fn new(changes: &Sender<Change>) -> Self {
        Self {
            changes: changes.subscribe(),
            end: Instant::now() + MAX_AGE,
        }
    }

    /// Waits for something that `matters`, and a bit longer, since changes often come together.
    /// Returns false when the page has to connect again.
    pub async fn wait(&mut self, matters: impl Fn(Change) -> bool, together: Duration) -> bool {
        tokio::select! {
            () = sleep_until(self.end) => return false,
            () = async {
                loop {
                    match self.changes.recv().await {
                        Ok(change) if change == Change::Unknown || matters(change) => break,
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => break,
                        Err(RecvError::Closed) => pending().await,
                    }
                }
            } => {}
        }
        sleep(together).await;
        true
    }
}

/// Server-sent events, which proxies should pass on at once.
pub fn events(stream: impl Stream<Item = Result<Event, Infallible>> + Send + 'static) -> Response {
    let no_buffer = [(HeaderName::from_static("x-accel-buffering"), "no")];
    let events = Sse::new(stream).keep_alive(KeepAlive::default());
    (no_buffer, events).into_response()
}
