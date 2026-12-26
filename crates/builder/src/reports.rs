use nixsmith_core::{BuilderEvent, EventBatch, LogPart};
use nixsmith_worker::{Server, ServerError};
use tokio::sync::Mutex;

/// Where a builder says what it did.
pub trait Reports {
    fn send(&self, event: BuilderEvent) -> impl Future<Output = Result<(), ServerError>>;

    fn send_log(&self, part: LogPart) -> impl Future<Output = Result<(), ServerError>>;
}

/// Numbers the events, and sends them one after another.
pub struct ServerReports<'a> {
    server: &'a Server,
    next: Mutex<u64>,
}

impl<'a> ServerReports<'a> {
    pub fn new(server: &'a Server) -> Self {
        Self {
            server,
            next: Mutex::new(1),
        }
    }
}

impl Reports for ServerReports<'_> {
    async fn send(&self, event: BuilderEvent) -> Result<(), ServerError> {
        let mut next = self.next.lock().await;
        let batch = EventBatch {
            first: *next,
            events: vec![event],
        };
        self.server.send_events(&batch).await?;
        *next += 1;
        Ok(())
    }

    async fn send_log(&self, part: LogPart) -> Result<(), ServerError> {
        self.server.send_log(&part).await
    }
}
