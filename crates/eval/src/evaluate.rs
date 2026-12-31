use std::io;

use evix::{Config, Session};
use futures::StreamExt;
use nixsmith_core::shorten_reason;

use crate::output::Offer;
use crate::select::select;
use crate::{NixLines, Output};

/// An evaluation has no limit of its own, since its pod does.
const NO_LIMIT: u64 = u64::MAX;

/// What to evaluate.
#[derive(Clone, Debug)]
pub struct Evaluation {
    pub flake: String,
    pub kinds: Vec<String>,
    pub systems: Vec<String>,
    pub features: Vec<String>,
    /// More of Nix's settings, each with its value.
    pub settings: Vec<(String, String)>,
    pub workers: usize,
    pub memory: WorkerMemory,
}

/// How much each worker may use, in MiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerMemory {
    /// It starts again after an output if it has used more than this.
    pub restart: u64,
    /// An output that needs more fails.
    pub limit: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum EvaluationError {
    #[error("could not read a derivation")]
    Read(#[from] io::Error),
    /// The flake as a whole is unusable.
    #[error("{0}")]
    Flake(String),
}

/// Evaluates each output on its own, so one that is broken does not stop the others. Calls `log`
/// with each line that Nix prints meanwhile.
///
/// This starts the running program again for each worker, so that has to call `run_if_worker`.
pub async fn evaluate(
    evaluation: &Evaluation,
    printed: &mut NixLines,
    log: &dyn Fn(&str),
) -> Result<Vec<Output>, EvaluationError> {
    let session = Session::open(config(evaluation)).await.map_err(unusable)?;
    let offer = Offer {
        systems: &evaluation.systems,
        features: &evaluation.features,
        memory: evaluation.memory.limit,
    };
    let mut outputs = Vec::new();
    let result = {
        let mut events = std::pin::pin!(session.stream());
        loop {
            tokio::select! {
                Some(line) = printed.lines.recv() => log(&line),
                event = events.next() => match event {
                    Some(Ok(event)) => match offer.output(event, |path| std::fs::read(path.full())) {
                        Ok(output) => outputs.extend(output),
                        Err(error) => break Err(error),
                    },
                    Some(Err(error)) => break Err(unusable(error)),
                    None => break Ok(()),
                },
            }
        }
    };
    printed.finish(log);
    result.map(|()| outputs)
}

fn unusable(error: evix::Error) -> EvaluationError {
    EvaluationError::Flake(shorten_reason(&error.to_string()))
}

fn config(evaluation: &Evaluation) -> Config {
    let restart = usize::try_from(evaluation.memory.restart).unwrap_or(usize::MAX);
    let mut config = Config::expr(select(
        &evaluation.flake,
        &evaluation.kinds,
        &evaluation.systems,
    ))
    .builder()
    .workers(evaluation.workers)
    .max_memory_size(restart)
    .item_timeout_seconds(NO_LIMIT);
    for (name, value) in &evaluation.settings {
        config = config.nix_option(name, value);
    }
    // Last, so that a flake cannot change it.
    config.nix_option("pure-eval", "true").build()
}
