use nixsmith_api::MemoryRequest;
use nixsmith_k8s::WorkerPods;
use tokio::sync::mpsc::Receiver;
use tracing::{info, warn};

use crate::scheduler::BUILD;

/// Gives running builder pods more memory. If that does not work, the pod asks again.
pub async fn run(pods: &WorkerPods, mut requests: Receiver<MemoryRequest>) {
    while let Some(MemoryRequest { attempt, limit }) = requests.recv().await {
        match pods.more_memory(BUILD, attempt, limit).await {
            Ok(Some(memory)) => info!(%attempt, limit, memory, "a builder gets more memory"),
            Ok(None) => {}
            Err(error) => {
                let error = &error as &dyn std::error::Error;
                warn!(error, %attempt, "could not give a builder more memory");
            }
        }
    }
}
