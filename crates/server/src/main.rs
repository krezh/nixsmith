//! Nixsmith's server.

mod cache_controller;
mod cleaner;
mod controller;
#[cfg(test)]
mod fake_host;
mod git_hosts;
mod input_credentials;
mod jobs;
mod log_archiver;
mod login;
mod memory;
mod metrics;
mod metrics_text;
mod monitoring;
mod planner;
mod pods;
mod repo_checks;
mod repo_policy;
mod role;
mod saved_settings;
mod scheduler;
mod served_cache;
mod served_repos;
mod start;
mod statuses;
mod stop_signal;
mod storage_check;
mod wake;

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().init();
    match start::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = &error as &dyn std::error::Error, "stopped");
            ExitCode::FAILURE
        }
    }
}
