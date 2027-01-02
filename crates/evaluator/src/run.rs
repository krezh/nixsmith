use std::cell::RefCell;
use std::error::Error;
use std::io;
use std::path::Path;

use nixsmith_core::{EvaluationJob, EventBatch, StorePath, WorkerEvent};
use nixsmith_eval::{
    Evaluation, EvaluationError, FlakeConfig, Graph, NixLines, Output, Warnings, evaluate,
    fetch_inputs, fetched_inputs,
};
use nixsmith_worker::{
    JobError, LogBuffer, NixSettings, Server, ServerError, UploadError, WORK_FOLDER, read_job,
    stay_alive, upload_derivation_files, upload_derivations, upload_paths, wait_for_isolation,
};
use tracing::{info, warn};

use crate::resources::{self, Resources};
use crate::source::{self, SourceError};

/// A problem with the pod or the server. The server then starts another pod.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("could not read or write a file")]
    File(#[from] io::Error),
    #[error(transparent)]
    Job(#[from] JobError),
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error(transparent)]
    Evaluation(EvaluationError),
}

pub async fn run(printed: NixLines) -> Result<(), RunError> {
    let job: EvaluationJob = read_job()?;
    let server = Server::new(&job.server, &job.token)?;
    tokio::select! {
        result = work(&job, &server, printed) => result,
        // Ends first if the server cancelled the attempt.
        error = stay_alive::<WorkerEvent>(&server) => Err(error.into()),
    }
}

async fn work(job: &EvaluationJob, server: &Server, mut printed: NixLines) -> Result<(), RunError> {
    if job.needs_isolation
        && let Err(error) = wait_for_isolation().await
    {
        // Another pod would have the same problem.
        let error = Some(error.to_string());
        let events = vec![WorkerEvent::Finished { error }];
        server.send_events(&EventBatch { first: 1, events }).await?;
        return Ok(());
    }
    let work = Path::new(WORK_FOLDER);
    nix_settings(job).write(work)?;
    let source = source::fetch(job, work).await?;
    let title = source::title(&source, work).await?;
    let mut events = vec![WorkerEvent::CommitRead { title }];
    let mut config = FlakeConfig::default();
    if job.accept_flake_config {
        config = FlakeConfig::read(&source, &job.commit).await?;
        let (urls, public_keys) = (config.caches(), config.public_keys());
        // Not their addresses, which can have a password.
        info!(caches = urls.len(), "caches in the nixConfig");
        events.push(WorkerEvent::CachesNamed { urls, public_keys });
    }
    let first = events.len() as u64 + 1;
    server.send_events(&EventBatch { first: 1, events }).await?;
    let Resources { workers, memory } = resources::for_evaluation();
    let evaluation = Evaluation {
        flake: format!(
            "git+file://{}?rev={}&shallow=1",
            source.display(),
            job.commit
        ),
        kinds: job.kinds.clone(),
        systems: job.systems.clone(),
        features: job.features.clone(),
        settings: config.settings.clone(),
        workers,
        memory,
    };
    let log = LogBuffer::new(None, job.log_limit);
    let warnings = RefCell::new(Warnings::default());
    let evaluate = async {
        let outputs = async {
            let log = |line: &str| {
                warnings.borrow_mut().read(line);
                log.add(line);
            };
            for name in &config.ignored {
                log(&format!("The flake's setting {name:?} is not used"));
            }
            fetch_inputs(&evaluation.flake, &evaluation.settings, &log).await?;
            let inputs = match job.cache_inputs {
                true => fetched_inputs(&source).await?,
                false => vec![],
            };
            info!(inputs = inputs.len(), workers, ?memory, "evaluating");
            let evaluate = evaluate(&evaluation, &mut printed, &log);
            let cache = async {
                cache_inputs(server, &inputs).await;
                Ok(())
            };
            // Does not wait for the inputs if the evaluation fails.
            let (outputs, ()) = tokio::try_join!(evaluate, cache)?;
            Ok(outputs)
        };
        let outputs = outputs.await;
        log.close();
        outputs
    };
    let send = log.send(async |part| server.send_log(&part).await);
    let (outputs, sent) = tokio::join!(evaluate, send);
    sent?;
    let warnings = warnings.into_inner().found();
    let warned = (!warnings.is_empty()).then_some(WorkerEvent::Warned { warnings });
    let mut events = Vec::from_iter(warned);
    let outputs = match outputs {
        Ok(outputs) => outputs,
        Err(EvaluationError::Flake(error)) => {
            events.push(WorkerEvent::Finished { error: Some(error) });
            server.send_events(&EventBatch { first, events }).await?;
            return Ok(());
        }
        Err(error) => return Err(RunError::Evaluation(error)),
    };

    let found = outputs.iter().filter_map(|output| match output {
        Output::Found { derivation, .. } => Some(derivation.clone()),
        _ => None,
    });
    let graph = Graph::read(found.collect(), |path| std::fs::read(path.full())).await?;
    let uploaded = upload_derivations(server, &graph.order).await?;
    info!(all = graph.order.len(), uploaded, "derivations");

    events.extend(outputs.into_iter().map(|output| event(output, &graph)));
    let next = first + events.len() as u64;
    server.send_all_events(first, events).await?;
    let needed = server.needed().await?;
    upload_derivation_files(server, &needed.derivations).await?;
    let uploaded = upload_paths(server, &needed.sources).await?;
    info!(
        derivations = needed.derivations.len(),
        sources = needed.sources.len(),
        uploaded,
        "needed for building"
    );
    let events = vec![WorkerEvent::Finished { error: None }];
    server
        .send_events(&EventBatch {
            first: next,
            events,
        })
        .await?;
    Ok(())
}

/// Later evaluations are only faster with these, so a problem does not stop this one.
async fn cache_inputs(server: &Server, inputs: &[StorePath]) {
    if inputs.is_empty() {
        return;
    }
    match upload_paths(server, inputs).await {
        Ok(uploaded) => info!(uploaded, "inputs"),
        Err(error) => warn!(error = &error as &dyn Error, "could not cache the inputs"),
    }
}

fn nix_settings(job: &EvaluationJob) -> NixSettings {
    let mut others = vec![(
        "allow-import-from-derivation",
        job.import_from_derivation.to_string(),
    )];
    let tokens = job.access_tokens.clone();
    others.extend(tokens.map(|tokens| ("access-tokens", tokens)));
    NixSettings {
        server: job.server.clone(),
        token: job.token.clone(),
        upstreams: job.upstreams.clone(),
        public_keys: job.public_keys.clone(),
        netrc: job.netrc.clone(),
        others,
    }
}

fn event(output: Output, graph: &Graph) -> WorkerEvent {
    match output {
        Output::Found {
            attribute,
            derivation,
        } => match graph.unusable.get(&derivation) {
            Some(reason) => WorkerEvent::OutputFailed {
                attribute,
                reason: reason.clone(),
            },
            None => WorkerEvent::OutputFound {
                attribute,
                derivation,
            },
        },
        Output::Failed { attribute, reason } => WorkerEvent::OutputFailed { attribute, reason },
        Output::Skipped { attribute, reason } => WorkerEvent::OutputSkipped { attribute, reason },
    }
}
