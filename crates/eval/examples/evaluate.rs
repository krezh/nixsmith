//! Evaluates the flake given as argument, and prints its outputs and the size of the graph.
//! `EXAMPLE_LIMIT` is the most memory for one output, in MiB.

use std::process::ExitCode;

use nixsmith_eval::{
    Evaluation, Graph, NixLines, NixLog, OnlyNix, Output, WorkerMemory, evaluate, fetch_inputs,
    run_if_worker,
};
use tracing_subscriber::layer::{Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The workers are this program again without its arguments, but with its environment.
const LIMIT: &str = "EXAMPLE_LIMIT";

fn limit() -> u64 {
    let given = std::env::var(LIMIT).ok();
    given.and_then(|limit| limit.parse().ok()).unwrap_or(4096)
}

fn main() -> Result<ExitCode> {
    if run_if_worker(limit)? {
        return Ok(ExitCode::SUCCESS);
    }
    let (log, mut printed) = NixLog::new();
    tracing_subscriber::registry()
        .with(log.with_filter(OnlyNix))
        .init();
    tokio::runtime::Runtime::new()?.block_on(run(&mut printed))?;
    Ok(ExitCode::SUCCESS)
}

async fn run(printed: &mut NixLines) -> Result<()> {
    let flake = std::env::args()
        .nth(1)
        .ok_or("give the address of a flake")?;
    let kinds = ["packages", "checks", "nixosConfigurations", "devShells"];
    let log = |line: &str| eprintln!("{}", line.trim_end());
    fetch_inputs(&flake, &[], &log).await?;
    let evaluation = Evaluation {
        flake,
        kinds: kinds.map(String::from).into(),
        systems: vec!["x86_64-linux".into()],
        features: vec!["benchmark".into(), "big-parallel".into()],
        settings: vec![],
        workers: 1,
        memory: WorkerMemory {
            restart: 1500,
            limit: limit(),
        },
    };
    let mut graph = Graph::default();
    for output in evaluate(&evaluation, printed, &log).await? {
        if let Output::Found { derivation, .. } = &output {
            graph.add(derivation, |path| std::fs::read(path.full()))?;
        }
        println!("{output:?}");
    }
    println!(
        "{} derivations, {} unusable",
        graph.order.len(),
        graph.unusable.len()
    );
    Ok(())
}
