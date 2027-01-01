use std::collections::VecDeque;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::response::sse::Event;
use futures::stream;
use nixsmith_core::views::StepLines;
use nixsmith_logs::LogReader;
use nixsmith_store::{Change, RunningLog};
use tracing::warn;

use super::live::{Follower, events};
use super::logs::EVALUATION;
use super::viewer::Viewer;
use crate::error::ApiError;
use crate::state::ApiState;

/// Lines that arrive within this time are shown together.
const TOGETHER: Duration = Duration::from_millis(300);
/// The most lines of a log that are sent at once. Pages show only the end of it.
const LINES: usize = 200;
/// About how much is read of a log that is long already.
const END: u64 = 16 * 1024;

/// Sends the new lines of every log that is being written for a build, in one connection, because
/// browsers allow only a few.
pub async fn follow(
    State(state): State<ApiState>,
    viewer: Viewer,
    Path(build): Path<i64>,
) -> Result<Response, ApiError> {
    viewer.build(&state, build).await?;
    let page = Page {
        follower: Follower::new(&state.changes),
        state,
        build,
        logs: None,
        ready: VecDeque::new(),
    };
    Ok(events(stream::unfold(page, |mut page| async move {
        match page.next().await {
            Ok(lines) => {
                let event = Event::default().event("lines").json_data(lines?).ok()?;
                Some((Ok(event), page))
            }
            Err(error) => {
                let error = &error as &dyn std::error::Error;
                warn!(error, "a page has to connect again");
                None
            }
        }
    })))
}

struct Page {
    state: ApiState,
    build: i64,
    follower: Follower,
    /// Nothing until it was looked which there are.
    logs: Option<Vec<Log>>,
    /// What is sent next.
    ready: VecDeque<StepLines>,
}

struct Log {
    name: String,
    reader: LogReader,
    /// Whether nothing of it was sent yet.
    is_new: bool,
}

impl Page {
    async fn next(&mut self) -> Result<Option<StepLines>, ApiError> {
        loop {
            if let Some(lines) = self.ready.pop_front() {
                return Ok(Some(lines));
            }
            let Some(mut logs) = self.logs.take() else {
                let logs = self.update(Vec::new()).await?;
                self.logs = Some(logs);
                continue;
            };
            let own: Vec<Change> = logs.iter().map(Log::change).collect();
            let matters = |change| change == Change::Builds || own.contains(&change);
            let Some(changes) = self.follower.next(matters, TOGETHER).await else {
                return Ok(None);
            };
            let is_same = |change: &Change| matches!(change, Change::Log(_));
            if changes.iter().all(is_same) {
                for log in &mut logs {
                    if changes.contains(&log.change()) {
                        self.ready.extend(log.read().await?);
                    }
                }
            } else {
                logs = self.update(logs).await?;
            }
            self.logs = Some(logs);
        }
    }

    /// Looks which logs there are now, and reads all of them. Those that have ended are read too,
    /// because pods send the whole log before the result.
    async fn update(&mut self, mut logs: Vec<Log>) -> Result<Vec<Log>, ApiError> {
        let found = self.state.database.running_logs(self.build).await?;
        for RunningLog { derivation, id } in &found {
            if !logs.iter().any(|log| log.reader.id() == id) {
                let (database, storage) = (&self.state.database, &self.state.storage);
                let start = database.log_end(id, END).await?;
                logs.push(Log {
                    name: derivation.clone().unwrap_or_else(|| EVALUATION.into()),
                    reader: LogReader::new(database.clone(), storage.clone(), *id, start),
                    is_new: true,
                });
            }
        }
        for log in &mut logs {
            self.ready.extend(log.read().await?);
        }
        logs.retain(|log| found.iter().any(|found| found.id == *log.reader.id()));
        Ok(logs)
    }
}

impl Log {
    fn change(&self) -> Change {
        Change::Log(self.reader.id().attempt)
    }

    async fn read(&mut self) -> Result<Option<StepLines>, ApiError> {
        let mut text = String::new();
        while let Some(more) = self.reader.read().await? {
            text.push_str(&more);
            let mut starts = text.trim_end_matches('\n').rmatch_indices('\n');
            if let Some((before, _)) = starts.nth(LINES - 1) {
                text.drain(..=before);
            }
        }
        if text.is_empty() {
            return Ok(None);
        }
        let is_start = std::mem::take(&mut self.is_new);
        let log = self.name.clone();
        Ok(Some(StepLines {
            log,
            text,
            is_start,
        }))
    }
}
