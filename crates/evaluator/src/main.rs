//! Runs in a pod, and evaluates the flake of one build.

mod resources;
mod run;
mod source;

use std::error::Error;
use std::process::ExitCode;

use nixsmith_eval::{NixLog, OnlyNix, run_if_worker};
use tokio::runtime::Runtime;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::layer::{Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

fn main() -> ExitCode {
    // Before anything else, because Nix does not expect other threads.
    match run_if_worker(|| resources::for_evaluation().memory.limit) {
        Ok(false) => {}
        Ok(true) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    let (nix_log, printed) = NixLog::new();
    let log = tracing_subscriber::fmt::layer().with_filter(LevelFilter::INFO);
    tracing_subscriber::registry()
        .with(log)
        .with(nix_log.with_filter(OnlyNix))
        .init();
    let result = Runtime::new()
        .map_err(run::RunError::from)
        .and_then(|runtime| runtime.block_on(run::run(printed)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = &error as &dyn Error, "stopped");
            ExitCode::FAILURE
        }
    }
}
