use std::time::Duration;

use axum::http::HeaderMap;
use axum::response::Response;
use axum::response::sse::Event;
use futures::stream;
use nixsmith_core::StorePath;
use nixsmith_core::views::LogLines;
use nixsmith_logs::LogReader;
use nixsmith_store::Change;
use tracing::warn;
use uuid::Uuid;

use super::live::{Follower, events};
use crate::error::ApiError;
use crate::state::ApiState;

/// Lines that arrive within this time are shown together.
const TOGETHER: Duration = Duration::from_millis(200);

struct Page {
    state: ApiState,
    build: i64,
    derivation: Option<StorePath>,
    follower: Follower,
    /// What the page has already, if it was connected before.
    known: Option<(Uuid, u64)>,
    reader: Option<LogReader>,
    is_finished: bool,
}

/// Sends what is in the log, and then each new line. If the pod is lost, goes on with the log of
/// the next one. The event `end` says that nothing more comes.
pub fn follow(
    state: ApiState,
    build: i64,
    derivation: Option<StorePath>,
    headers: &HeaderMap,
) -> Response {
    let page = Page {
        follower: Follower::new(&state.changes),
        state,
        build,
        derivation,
        known: known(headers),
        reader: None,
        is_finished: false,
    };
    events(stream::unfold(page, |mut page| async move {
        match page.next().await {
            Ok(event) => event.map(|event| (Ok(event), page)),
            Err(error) => {
                let error = &error as &dyn std::error::Error;
                warn!(error, "a page has to connect again");
                None
            }
        }
    }))
}

/// Browsers send the id of the last event when they connect again.
fn known(headers: &HeaderMap) -> Option<(Uuid, u64)> {
    let id = headers.get("last-event-id")?.to_str().ok()?;
    let (attempt, position) = id.split_once(':')?;
    Some((attempt.parse().ok()?, position.parse().ok()?))
}

impl Page {
    async fn next(&mut self) -> Result<Option<Event>, ApiError> {
        while !self.is_finished {
            let database = &self.state.database;
            let found = database.find_log(self.build, self.derivation.as_ref());
            let Some(found) = found.await? else {
                return Ok(None);
            };
            if let Some(id) = found.id
                && self.reader.as_ref().map(LogReader::id) != Some(&id)
            {
                let known = self.known.take().filter(|known| known.0 == id.attempt);
                let position = known.map_or(0, |(_, position)| position);
                let (database, storage) = (database.clone(), self.state.storage.clone());
                self.reader = Some(LogReader::new(database, storage, id, position));
            }
            if let Some(event) = self.lines().await? {
                return Ok(Some(event));
            }
            // Pods send the whole log before the result, so nothing can be missing here.
            if !found.is_running {
                self.is_finished = true;
                // Browsers ignore events without data.
                return Ok(Some(Event::default().event("end").data("{}")));
            }
            let own = found.id.map(|id| Change::Log(id.attempt));
            let matters = |change| change == Change::Builds || Some(change) == own;
            if !self.follower.wait(matters, TOGETHER).await {
                return Ok(None);
            }
        }
        Ok(None)
    }

    async fn lines(&mut self) -> Result<Option<Event>, ApiError> {
        let Some(reader) = &mut self.reader else {
            return Ok(None);
        };
        let is_start = reader.position() == 0;
        let Some(text) = reader.read().await? else {
            return Ok(None);
        };
        let id = format!("{}:{}", reader.id().attempt, reader.position());
        let event = Event::default().event("lines").id(id);
        Ok(event.json_data(LogLines { text, is_start }).ok())
    }
}
