use std::convert::Infallible;
use std::time::Duration;

use axum::response::sse::Event;
use futures::{Stream, stream};
use nixsmith_store::Change;
use serde::Serialize;
use tokio::sync::broadcast::Sender;
use tracing::warn;

use super::live::Follower;
use crate::error::ApiError;

/// What a page shows, and when to look again.
pub struct Page<L> {
    pub matters: fn(Change) -> bool,
    /// Changes that arrive within this time are shown together.
    pub together: Duration,
    pub load: L,
}

/// Sends all of it now, and again whenever it is different. The event is called `page`.
pub fn follow<T, L, F>(
    changes: &Sender<Change>,
    page: Page<L>,
) -> impl Stream<Item = Result<Event, Infallible>> + Send + use<T, L, F>
where
    T: PartialEq + Serialize + Send,
    L: Fn() -> F + Send,
    F: Future<Output = Result<T, ApiError>> + Send,
{
    let start = (Follower::new(changes), page, None);
    stream::unfold(start, |(mut follower, page, mut shown)| async move {
        loop {
            if shown.is_some() && !follower.wait(page.matters, page.together).await {
                return None;
            }
            let now = match (page.load)().await {
                Ok(now) => now,
                Err(ApiError::NotFound) => return None,
                Err(error) => {
                    let error = &error as &dyn std::error::Error;
                    warn!(error, "a page has to connect again");
                    return None;
                }
            };
            if shown.as_ref() != Some(&now) {
                let event = Event::default().event("page").json_data(&now).ok()?;
                shown = Some(now);
                return Some((Ok(event), (follower, page, shown)));
            }
        }
    })
}
