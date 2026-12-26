use nixsmith_client::{Connection, Patience, ServerError};
use nixsmith_core::{
    BuilderEvent, EventBatch, LogPart, MemoryReport, Needed, StepDerivation, StorePath, WorkerEvent,
};
use reqwest::Method;
use serde::Serialize;

use crate::batches::batches;

/// Something that a kind of pod reports.
pub trait Event: Serialize {
    const ENDPOINT: &str;
}

impl Event for WorkerEvent {
    const ENDPOINT: &str = "events";
}

impl Event for BuilderEvent {
    const ENDPOINT: &str = "step/events";
}

/// The server's worker endpoints, for one attempt.
#[derive(Clone)]
pub struct Server {
    pub(crate) connection: Connection,
}

impl Server {
    pub fn new(url: &str, token: &str) -> Result<Self, ServerError> {
        let connection = Connection::new(url, Some(token), Patience::Endless)?;
        Ok(Self { connection })
    }

    pub async fn missing_derivations(
        &self,
        paths: &[StorePath],
    ) -> Result<Vec<StorePath>, ServerError> {
        self.connection
            .ask(Method::POST, "derivations/missing", Some(paths))
            .await
    }

    /// What this build still needs. Only complete after all its outputs were sent.
    pub async fn needed(&self) -> Result<Needed, ServerError> {
        self.connection.get("needed").await
    }

    /// Those of the paths that are in no cache.
    pub async fn missing_paths(&self, paths: &[StorePath]) -> Result<Vec<StorePath>, ServerError> {
        self.connection
            .ask(Method::POST, "paths/missing", Some(paths))
            .await
    }

    pub async fn send_events<E: Event>(&self, batch: &EventBatch<E>) -> Result<(), ServerError> {
        self.tell(E::ENDPOINT, batch).await
    }

    /// Sends any number of events, of which the first has this number.
    pub async fn send_all_events<E: Event>(
        &self,
        first: u64,
        events: Vec<E>,
    ) -> Result<(), ServerError> {
        for batch in batches(first, events)? {
            self.send_events(&batch).await?;
        }
        Ok(())
    }

    pub async fn send_log(&self, part: &LogPart) -> Result<(), ServerError> {
        self.tell("log", part).await
    }

    pub async fn report_memory(&self, report: MemoryReport) -> Result<(), ServerError> {
        self.tell("step/memory", &report).await
    }

    async fn tell(&self, endpoint: &str, body: &impl Serialize) -> Result<(), ServerError> {
        self.connection
            .tell(Method::POST, endpoint, Some(body))
            .await
    }

    /// What this builder has to build.
    pub async fn step_derivations(&self) -> Result<Vec<StepDerivation>, ServerError> {
        self.connection.get("step").await
    }

    /// The compressed `.drv` files of what this builder has to build.
    pub(crate) async fn step_recipes(&self) -> Result<Vec<u8>, ServerError> {
        let request = || Ok(self.connection.request(Method::GET, "step/recipes"));
        self.connection.send(request).await
    }

    pub(crate) async fn put_derivations(
        &self,
        endpoint: &str,
        compressed: Vec<u8>,
    ) -> Result<(), ServerError> {
        let body = bytes::Bytes::from(compressed);
        let request = || {
            let request = self.connection.request(Method::PUT, endpoint);
            Ok(request.body(body.clone()))
        };
        self.connection.send(request).await.map(drop)
    }
}
