use std::env::var;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout};

/// How long a network plugin may take to apply its rules to a new pod.
const PATIENCE: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(200);
/// Some plugins refuse forbidden connections, and others never answer them.
const NO_ANSWER: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum IsolationError {
    #[error(
        "Untrusted code does not run here, because the pod can reach the Kubernetes API. The \
         cluster needs a network plugin that enforces network policies, and the Helm chart's \
         policy has to be enabled"
    )]
    Reachable,
    #[error(
        "Untrusted code does not run here, because the pod does not know the address of the \
         Kubernetes API and cannot check that it is out of reach"
    )]
    Unknown,
}

/// Waits until the network policy applies to this pod. Some network plugins only get to it a
/// moment after the pod started, and others ignore policies.
pub async fn wait_for_isolation() -> Result<(), IsolationError> {
    // Kubernetes sets these in every container.
    let host = var("KUBERNETES_SERVICE_HOST").map_err(|_| IsolationError::Unknown)?;
    let port = var("KUBERNETES_SERVICE_PORT").ok();
    let port = port.and_then(|port| port.parse().ok());
    wait_until_out_of_reach(&host, port.ok_or(IsolationError::Unknown)?, PATIENCE).await
}

async fn wait_until_out_of_reach(
    host: &str,
    port: u16,
    patience: Duration,
) -> Result<(), IsolationError> {
    let end = Instant::now() + patience;
    while let Ok(Ok(_)) = timeout(NO_ANSWER, TcpStream::connect((host, port))).await {
        if Instant::now() >= end {
            return Err(IsolationError::Reachable);
        }
        sleep(PAUSE).await;
    }
    Ok(())
}

#[cfg(test)]
#[path = "isolation_test.rs"]
mod tests;
