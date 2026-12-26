//! Evaluates the flake given as argument, and prints its outputs and the size of the graph.

use nixsmith_eval::{Evaluation, Graph, Output, evaluate};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let flake = std::env::args()
        .nth(1)
        .ok_or("give the address of a flake")?;
    let kinds = ["packages", "checks", "nixosConfigurations", "devShells"];
    let evaluation = Evaluation {
        flake,
        kinds: kinds.map(String::from).into(),
        systems: vec!["x86_64-linux".into()],
        features: vec!["benchmark".into(), "big-parallel".into()],
        workers: 4,
        memory: 4096,
    };
    let mut graph = Graph::default();
    for output in evaluate(&evaluation, &|line| eprint!("{line}")).await? {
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
