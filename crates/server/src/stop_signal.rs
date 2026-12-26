use std::io;

use tokio::signal::unix::{Signal, SignalKind, signal};

/// The signals that ask this program to stop. As the first process of a container it would
/// otherwise ignore them, and Kubernetes would kill it after a while.
pub struct StopSignal {
    terminate: Signal,
    interrupt: Signal,
}

impl StopSignal {
    pub fn listen() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    pub async fn received(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}
