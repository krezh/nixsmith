use std::io;
use std::path::Path;

use nixsmith_core::{EvaluationJob, EventBatch, WorkerEvent};
use nixsmith_eval::{Evaluation, EvaluationError, Graph, NamedCaches, Output, evaluate};
use nixsmith_worker::{
    JobError, LogBuffer, NixSettings, Server, ServerError, UploadError, WORK_FOLDER, read_job,
    stay_alive, upload_derivation_files, upload_derivations, upload_paths, wait_for_isolation,
};
use tracing::info;

use crate::source::SourceError;
use crate::{resources, source};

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

pub async fn run() -> Result<(), RunError> {
    let job: EvaluationJob = read_job()?;
    let server = Server::new(&job.server, &job.token)?;
    tokio::select! {
        result = work(&job, &server) => result,
        // Ends first if the server cancelled the attempt.
        error = stay_alive::<WorkerEvent>(&server) => Err(error.into()),
    }
}

async fn work(job: &EvaluationJob, server: &Server) -> Result<(), RunError> {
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
    if job.accept_flake_config {
        let NamedCaches { urls, public_keys } = NamedCaches::read(&source, &job.commit).await?;
        info!(?urls, "caches in the nixConfig");
        events.push(WorkerEvent::CachesNamed { urls, public_keys });
    }
    let first = events.len() as u64 + 1;
    server.send_events(&EventBatch { first: 1, events }).await?;
    let (workers, memory) = resources::for_evaluation();
    let evaluation = Evaluation {
        flake: format!(
            "git+file://{}?rev={}&shallow=1",
            source.display(),
            job.commit
        ),
        kinds: job.kinds.clone(),
        systems: job.systems.clone(),
        features: job.features.clone(),
        workers,
        memory,
    };
    info!(workers, memory, "evaluating");
    let log = LogBuffer::new(None, job.log_limit);
    let evaluate = async {
        let outputs = evaluate(&evaluation, &|line| log.add(line)).await;
        log.close();
        outputs
    };
    let send = log.send(async |part| server.send_log(&part).await);
    let (outputs, sent) = tokio::join!(evaluate, send);
    sent?;
    let outputs = match outputs {
        Ok(outputs) => outputs,
        Err(EvaluationError::Flake(error)) => {
            let events = vec![WorkerEvent::Finished { error: Some(error) }];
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

    let events: Vec<WorkerEvent> = outputs.into_iter().map(|o| event(o, &graph)).collect();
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

fn nix_settings(job: &EvaluationJob) -> NixSettings {
    let mut others = vec![(
        "allow-import-from-derivation",
        job.import_from_derivation.to_string(),
    )];
    if job.accept_flake_config {
        others.push(("accept-flake-config", "true".into()));
    }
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
