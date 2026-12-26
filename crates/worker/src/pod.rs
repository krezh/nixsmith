use std::time::Duration;

use nixsmith_core::EventBatch;
use serde::de::DeserializeOwned;
use tokio::time::interval;

use crate::server::Event;
use crate::{Server, ServerError};

const JOB: &str = "/run/nixsmith/job.json";
/// Where a pod may write.
pub const WORK_FOLDER: &str = "/work";
const HEARTBEAT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("could not read the job")]
    File(#[from] std::io::Error),
    #[error("the job is not readable")]
    Contents(#[from] serde_json::Error),
}

/// Reads what this pod has to do.
pub fn read_job<J: DeserializeOwned>() -> Result<J, JobError> {
    Ok(serde_json::from_slice(&std::fs::read(JOB)?)?)
}

/// Tells the server regularly that the pod is alive. Ends if the server ended the attempt.
pub async fn stay_alive<E: Event>(server: &Server) -> ServerError {
    let mut heartbeat = interval(HEARTBEAT);
    let nothing = EventBatch::<E> {
        first: 1,
        events: Vec::new(),
    };
    loop {
        heartbeat.tick().await;
        if let Err(error) = server.send_events(&nothing).await {
            return error;
        }
    }
}
