use std::cell::RefCell;
use std::time::Duration;

use nixsmith_core::{LogPart, StorePath, plain_text};
use tokio::sync::Notify;
use tokio::time::sleep;

use crate::ServerError;

/// Lines that arrive within this time are sent together.
const COLLECT: Duration = Duration::from_secs(1);

/// The log of one build or evaluation, on its way to the server.
pub struct LogBuffer {
    derivation: Option<StorePath>,
    limit: u64,
    state: RefCell<State>,
    has_lines: Notify,
    is_closed: Notify,
}

#[derive(Default)]
struct State {
    /// What was not sent yet, after some that was.
    text: String,
    /// How many bytes of it were sent.
    sent: usize,
    /// How many bytes were taken out before it.
    start: u64,
    is_full: bool,
    is_closed: bool,
}

impl LogBuffer {
    /// Leaves out everything after `limit` bytes, and says so at the end.
    pub fn new(derivation: Option<StorePath>, limit: u64) -> Self {
        Self {
            derivation,
            limit,
            state: RefCell::default(),
            has_lines: Notify::new(),
            is_closed: Notify::new(),
        }
    }

    pub fn add(&self, line: &str) {
        let mut state = self.state.borrow_mut();
        if state.is_full {
            return;
        }
        let line = plain_text(line.trim_end_matches(['\n', '\r']));
        let size = state.start + (state.text.len() + line.len() + 1) as u64;
        if size > self.limit {
            state.is_full = true;
            let limit = self.limit / 1024 / 1024;
            state.text += &format!("[The log was cut off here, at the limit of {limit} MiB]\n");
        } else {
            state.text += &line;
            state.text.push('\n');
        }
        self.has_lines.notify_one();
    }

    /// Nothing more will be added.
    pub fn close(&self) {
        self.state.borrow_mut().is_closed = true;
        self.is_closed.notify_one();
    }

    /// Passes on what is added until the log is closed and everything has arrived.
    pub async fn send(
        &self,
        send: impl AsyncFn(LogPart) -> Result<(), ServerError>,
    ) -> Result<(), ServerError> {
        loop {
            tokio::select! {
                () = self.is_closed.notified() => {}
                () = self.has_lines.notified() => {
                    tokio::select! {
                        () = self.is_closed.notified() => {}
                        () = sleep(COLLECT) => {}
                    }
                }
            }
            let is_closed = self.state.borrow().is_closed;
            while let Some(part) = self.take() {
                send(part).await?;
            }
            if is_closed {
                return Ok(());
            }
        }
    }

    fn take(&self) -> Option<LogPart> {
        let mut state = self.state.borrow_mut();
        let rest = &state.text[state.sent..];
        if rest.is_empty() {
            return None;
        }
        let text = rest[..rest.floor_char_boundary(LogPart::MAX)].to_owned();
        let start = state.start + state.sent as u64;
        state.sent += text.len();
        // Not after each part, because that would copy the rest of a long log every time.
        if state.sent * 2 >= state.text.len() {
            let sent = std::mem::take(&mut state.sent);
            state.text = state.text.split_off(sent);
            state.start += sent as u64;
        }
        Some(LogPart {
            derivation: self.derivation.clone(),
            start,
            text,
        })
    }
}

#[cfg(test)]
mod tests;
