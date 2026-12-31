use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Filter, Layer};

/// Where evix reports what Nix prints in its workers.
const TARGET: &str = "evix::worker_process";
const FIELD: &str = "stderr";
/// How many lines can wait. evix cuts each one off at 16 KiB.
const MAX_WAITING: usize = 4096;

/// Takes the lines that Nix prints in the workers out of evix's own log. Has to be part of the
/// program's subscriber, with `OnlyNix` as its filter.
pub struct NixLog {
    lines: Sender<String>,
    left_out: Arc<AtomicU64>,
}

/// The lines that Nix prints while it evaluates.
pub struct NixLines {
    pub(crate) lines: Receiver<String>,
    left_out: Arc<AtomicU64>,
}

impl NixLog {
    pub fn new() -> (Self, NixLines) {
        let (sender, lines) = channel(MAX_WAITING);
        let left_out = Arc::<AtomicU64>::default();
        let log = Self {
            lines: sender,
            left_out: left_out.clone(),
        };
        (log, NixLines { lines, left_out })
    }
}

impl NixLines {
    /// Passes on what is still waiting, and says so if Nix printed more than could be kept.
    pub(crate) fn finish(&mut self, log: &dyn Fn(&str)) {
        while let Ok(line) = self.lines.try_recv() {
            log(&line);
        }
        let left_out = self.left_out.swap(0, Ordering::Relaxed);
        if left_out > 0 {
            log(&format!(
                "[{left_out} lines came too fast and are left out]"
            ));
        }
    }
}

impl<S: Subscriber> Layer<S> for NixLog {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut line = Line(None);
        event.record(&mut line);
        if let Some(line) = line.0 {
            // Nobody listens once the evaluation is over.
            if let Err(TrySendError::Full(_)) = self.lines.try_send(line) {
                self.left_out.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

struct Line(Option<String>);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == FIELD {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

/// Lets only events through that can have such a line.
pub struct OnlyNix;

impl<S> Filter<S> for OnlyNix {
    fn enabled(&self, metadata: &Metadata<'_>, _: &Context<'_, S>) -> bool {
        metadata.target() == TARGET && metadata.fields().field(FIELD).is_some()
    }
}

#[cfg(test)]
#[path = "nix_log_test.rs"]
mod tests;
