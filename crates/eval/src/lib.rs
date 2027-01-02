//! Evaluates flakes with evix.

mod evaluate;
mod flake_config;
mod graph;
mod inputs;
mod nix_log;
mod output;
mod select;
mod warnings;
mod worker;

pub use evaluate::{Evaluation, EvaluationError, WorkerMemory, evaluate};
pub use flake_config::FlakeConfig;
pub use graph::Graph;
pub use inputs::{fetch_inputs, fetched_inputs};
pub use nix_log::{NixLines, NixLog, OnlyNix};
pub use output::Output;
pub use warnings::Warnings;
pub use worker::{WorkerError, run_if_worker};
