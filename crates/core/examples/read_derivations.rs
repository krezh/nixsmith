//! Reads the `.drv` files named on stdin, each after what it needs, and checks their output
//! paths. Prints each with everything it refers to. The output can be compared with
//! `nix-store --query --references`.

use std::collections::HashMap;
use std::io::stdin;

use nixsmith_core::{Derivation, StorePath};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut hashes = HashMap::new();
    for line in stdin().lines() {
        let line = line?;
        let contents = std::fs::read(&line)?;
        let path: StorePath = line.parse()?;
        let derivation = Derivation::read(&path, &contents)?;
        let hash = derivation
            .check_outputs(&path, &contents, |input| hashes.get(input).copied())
            .map_err(|error| format!("{line}: {error}"))?;
        hashes.insert(path, hash);
        let mut references = derivation.references();
        references.sort_unstable();
        for reference in references {
            println!("{line} {}", reference.full());
        }
    }
    Ok(())
}
