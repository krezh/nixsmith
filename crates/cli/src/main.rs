//! Nixsmith's command line program.

mod access;
mod arguments;
mod browser_login;
mod commands;
mod endpoint;
mod events;
mod output;
mod problem;
mod results;
mod session;
mod table;

use std::process::ExitCode;

use clap::Parser;
use tracing::Level;

use arguments::Arguments;
use output::say;
use problem::Problem;

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(Level::WARN)
        .with_target(false)
        .without_time()
        .init();
    match commands::run(arguments).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        // Whoever read the output has seen enough.
        Err(Problem::Closed) => ExitCode::SUCCESS,
        Err(problem) => {
            say(&format!("nixsmith: {}", problem.with_causes()));
            ExitCode::from(2)
        }
    }
}
