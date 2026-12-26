use std::collections::HashMap;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use nixsmith_core::{BuilderEvent, Recipe, StepDerivation, StorePath};
use nixsmith_engine::{BuildRequest, Engine, EngineError, Outcome};
use nixsmith_worker::{LogBuffer, ServerError, UploadError};
use tracing::{info, warn};

use crate::cores::{cores_for, parallel_builds};
use crate::queue::Queue;
use crate::reports::Reports;

/// A problem with the pod or the server. The server then starts another pod.
#[derive(Debug, thiserror::Error)]
pub enum StepError {
    #[error("could not get {0} from any cache, which a build needs")]
    MissingInput(StorePath),
    #[error("the server did not send the .drv file {0}")]
    MissingRecipe(StorePath),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    Upload(#[from] UploadError),
}

/// Where the outputs go.
pub trait Results {
    fn upload(&self, outputs: &[StorePath]) -> impl Future<Output = Result<(), UploadError>>;
}

pub struct Step<'a, E, R, U> {
    pub engine: &'a E,
    pub reports: &'a R,
    pub results: &'a U,
    pub derivations: &'a [StepDerivation],
    pub recipes: &'a HashMap<StorePath, Recipe>,
    pub cores: usize,
    /// The most bytes of each log.
    pub log_limit: u64,
}

impl<E: Engine, R: Reports, U: Results> Step<'_, E, R, U> {
    /// Builds everything that does not need something that failed, and uploads each result at
    /// once.
    pub async fn run(&self) -> Result<(), StepError> {
        let by_path: HashMap<&StorePath, &StepDerivation> = self
            .derivations
            .iter()
            .map(|d| (&d.derivation, d))
            .collect();
        let mut queue = Queue::new(self.derivations);
        let mut running = FuturesUnordered::new();
        loop {
            while running.len() < parallel_builds(self.cores)
                && let Some(next) = queue.next()
            {
                let cores = cores_for(self.cores, running.len());
                running.push(self.build(by_path[&next], cores));
            }
            let Some(result) = running.next().await else {
                break;
            };
            let (derivation, is_built) = result?;
            if is_built {
                queue.succeeded(derivation);
            }
        }
        self.reports.send(BuilderEvent::Finished).await?;
        Ok(())
    }

    async fn build<'d>(
        &self,
        step: &'d StepDerivation,
        cores: usize,
    ) -> Result<(&'d StorePath, bool), StepError> {
        let derivation = &step.derivation;
        let recipe = self.recipes.get(derivation);
        let recipe = recipe.ok_or_else(|| StepError::MissingRecipe(derivation.clone()))?;
        let missing = self.engine.fetch(&step.inputs).await?;
        if let Some(path) = missing.into_iter().next() {
            return Err(StepError::MissingInput(path));
        }
        let started = BuilderEvent::Started {
            derivation: derivation.clone(),
        };
        self.reports.send(started).await?;
        info!(%derivation, cores, "building");
        let request = BuildRequest {
            derivation,
            recipe,
            inputs: &step.inputs,
            cores,
        };
        let log = LogBuffer::new(Some(derivation.clone()), self.log_limit);
        let build = async {
            let outcome = self.engine.build(request, &|line| log.add(line)).await;
            log.close();
            outcome.map_err(StepError::from)
        };
        // The whole log arrives before the result, so nobody sees a finished build without it.
        let send = async {
            let sent = log.send(|part| self.reports.send_log(part)).await;
            sent.map_err(StepError::from)
        };
        let (outcome, ()) = tokio::try_join!(build, send)?;
        let is_built = outcome == Outcome::Built;
        let derivation = derivation.clone();
        let event = match outcome {
            Outcome::Built => {
                self.results.upload(&step.outputs).await?;
                info!(%derivation, "built and uploaded");
                BuilderEvent::Succeeded { derivation }
            }
            Outcome::Failed(reason) => {
                warn!(%derivation, reason, "failed");
                BuilderEvent::Failed { derivation, reason }
            }
        };
        self.reports.send(event).await?;
        Ok((&step.derivation, is_built))
    }
}

#[cfg(test)]
mod tests;
