use std::time::Duration;

use nixsmith_core::StorePath;
use tokio::time::sleep;
use tracing::warn;

use super::connection::Connection;
use crate::{BuildRequest, Engine, EngineError, Outcome};

/// How long to wait before each new attempt to fetch what is missing.
const FETCH_AGAIN: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(20),
];

/// Starts `nix-daemon` for each task. The settings, such as caches, come from nix.conf.
#[derive(Clone, Debug, Default)]
pub struct NixDaemon {
    /// Another store than this machine's, for tests.
    pub store: Option<String>,
}

impl Engine for NixDaemon {
    async fn fetch(&self, paths: &[StorePath]) -> Result<Vec<StorePath>, EngineError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut waits = FETCH_AGAIN.iter();
        loop {
            let mut connection = Connection::open(self.store.as_deref()).await?;
            let valid = connection.fetch(paths).await?;
            let missing = paths.iter().filter(|path| !valid.contains(path));
            let missing: Vec<StorePath> = missing.cloned().collect();
            if missing.is_empty() {
                return Ok(missing);
            }
            // One failed download makes Nix give up on all others, and it only prints why.
            let printed = connection.printed();
            warn!(
                missing = missing.len(),
                printed, "could not fetch everything"
            );
            let Some(wait) = waits.next() else {
                return Ok(missing);
            };
            sleep(*wait).await;
        }
    }

    async fn build(
        &self,
        request: BuildRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<Outcome, EngineError> {
        let mut connection = Connection::open(self.store.as_deref()).await?;
        connection.set_cores(request.cores).await?;
        connection.build(request, log).await
    }
}
