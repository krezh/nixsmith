use std::collections::{HashMap, HashSet};
use std::io;

use nixsmith_core::{Derivation, DerivationStream, StorePath, StreamError};
use tokio::task::spawn_blocking;

/// Everything that some derivations need, also indirectly.
#[derive(Debug, Default)]
pub struct Graph {
    /// Each one comes after what it needs.
    pub order: Vec<StorePath>,
    /// Why a derivation cannot be built, for it and for everything that needs it.
    pub unusable: HashMap<StorePath, String>,
    /// All of these.
    done: HashSet<StorePath>,
}

impl Graph {
    /// Reads what some derivations need. For a whole system this takes long, so it has a thread of
    /// its own.
    pub async fn read(
        roots: Vec<StorePath>,
        read: impl Fn(&StorePath) -> io::Result<Vec<u8>> + Send + 'static,
    ) -> io::Result<Self> {
        let build = move || {
            let mut graph = Self::default();
            for root in &roots {
                graph.add(root, &read)?;
            }
            Ok(graph)
        };
        spawn_blocking(build).await.map_err(io::Error::other)?
    }

    /// Adds a derivation with what it needs. The function returns the contents of a `.drv` file.
    pub fn add(
        &mut self,
        root: &StorePath,
        read: impl Fn(&StorePath) -> io::Result<Vec<u8>>,
    ) -> io::Result<()> {
        let mut open = vec![(root.clone(), None::<Vec<StorePath>>)];
        while let Some((path, inputs)) = open.pop() {
            if self.done.contains(&path) {
                continue;
            }
            if let Some(inputs) = inputs {
                let problem = inputs.iter().find_map(|input| self.unusable.get(input));
                match problem.cloned() {
                    Some(problem) => {
                        self.unusable.insert(path.clone(), problem);
                    }
                    None => self.order.push(path.clone()),
                }
                self.done.insert(path);
                continue;
            }
            let contents = read(&path)?;
            let derivation = match contents.len() > DerivationStream::MAX_CONTENTS {
                true => Err(StreamError::TooLarge.to_string()),
                false => Derivation::read(&path, &contents).map_err(|error| error.to_string()),
            };
            match derivation {
                Ok(derivation) => {
                    let inputs: Vec<StorePath> = derivation.inputs.into_keys().collect();
                    open.push((path, Some(inputs.clone())));
                    open.extend(inputs.into_iter().map(|input| (input, None)));
                }
                Err(error) => {
                    let problem = format!("{} cannot be built: {error}", path.full());
                    self.done.insert(path.clone());
                    self.unusable.insert(path, problem);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "graph_test.rs"]
mod tests;
