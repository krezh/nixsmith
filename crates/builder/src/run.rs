use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::thread::available_parallelism;

use nixsmith_core::{BuildJob, BuilderEvent, Recipe, StorePath};
use nixsmith_engine::NixDaemon;
use nixsmith_worker::{
    IsolationError, JobError, NixSettings, RecipesError, Server, ServerError, UploadError,
    WORK_FOLDER, download_recipes, read_job, stay_alive, upload_outputs, wait_for_isolation,
};
use tracing::info;

use crate::cores::usable_cores;
use crate::memory::watch_memory;
use crate::reports::ServerReports;
use crate::step::{Results, Step, StepError};

/// A problem with the pod or the server. The server then starts another pod.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Job(#[from] JobError),
    #[error("could not write Nix's settings")]
    Settings(#[from] io::Error),
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    Isolation(#[from] IsolationError),
    #[error(transparent)]
    Recipes(#[from] RecipesError),
    #[error("the .drv file {0} is not readable")]
    Recipe(StorePath),
    #[error(transparent)]
    Step(#[from] StepError),
}

pub async fn run() -> Result<(), RunError> {
    let job: BuildJob = read_job()?;
    let server = Server::new(&job.server, &job.token)?;
    let max_memory = job.max_memory.unwrap_or_default();
    tokio::select! {
        result = work(&job, &server) => result,
        () = watch_memory(&server, max_memory) => unreachable!("it never ends"),
        // Ends first if the server cancelled the attempt.
        error = stay_alive::<BuilderEvent>(&server) => Err(error.into()),
    }
}

async fn work(job: &BuildJob, server: &Server) -> Result<(), RunError> {
    if job.needs_isolation {
        wait_for_isolation().await?;
    }
    nix_settings(job).write(Path::new(WORK_FOLDER))?;
    let derivations = server.step_derivations().await?;
    let mut recipes = HashMap::new();
    for (path, contents) in download_recipes(server).await? {
        let recipe = Recipe::read(&contents).map_err(|_| RunError::Recipe(path.clone()))?;
        recipes.insert(path, recipe);
    }
    let cores = usable_cores(
        available_parallelism().map_or(1, usize::from),
        job.max_memory,
    );
    info!(derivations = derivations.len(), cores, "building a step");
    let step = Step {
        engine: &NixDaemon::default(),
        reports: &ServerReports::new(server),
        results: server,
        derivations: &derivations,
        recipes: &recipes,
        cores,
        log_limit: job.log_limit,
    };
    step.run().await?;
    info!("finished");
    Ok(())
}

impl Results for Server {
    async fn upload(&self, outputs: &[StorePath]) -> Result<(), UploadError> {
        upload_outputs(self, outputs).await
    }
}

fn nix_settings(job: &BuildJob) -> NixSettings {
    NixSettings {
        server: job.server.clone(),
        token: job.token.clone(),
        upstreams: job.upstreams.clone(),
        public_keys: job.public_keys.clone(),
        netrc: None,
        others: vec![
            ("system-features", job.features.join(" ")),
            ("extra-platforms", job.systems.join(" ")),
            // The store does not outlive the pod.
            ("fsync-metadata", "false".into()),
        ],
    }
}
