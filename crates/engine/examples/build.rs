//! Builds a `.drv` file the way a builder pod does: build <store> <.drv file> [inputs...]
//!
//! The inputs have to be in the store, or in a cache that nix.conf names.

use nixsmith_core::{Recipe, StorePath};
use nixsmith_engine::{BuildRequest, Engine, NixDaemon};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let mut arguments = std::env::args().skip(1);
    let engine = NixDaemon {
        store: arguments.next(),
    };
    let derivation: StorePath = arguments.next().ok_or("no .drv file given")?.parse()?;
    let inputs: Vec<StorePath> = arguments
        .map(|path| path.parse())
        .collect::<Result<_, _>>()?;
    println!("missing: {:?}", engine.fetch(&inputs).await?);
    let request = BuildRequest {
        derivation: &derivation,
        recipe: &Recipe::read(&std::fs::read(derivation.full())?)?,
        inputs: &inputs,
        cores: 3,
    };
    println!(
        "{:?}",
        engine.build(request, &|line| println!("> {line}")).await?
    );
    Ok(())
}
