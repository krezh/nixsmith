use nixsmith_core::{StorePath, shorten_reason};

use super::connection::Connection;
use crate::{BuildRequest, EngineError, Outcome};

mod operation {
    pub const SET_OPTIONS: u64 = 19;
    pub const QUERY_VALID_PATHS: u64 = 31;
    pub const BUILD_DERIVATION: u64 = 36;
}

/// Statuses of a build that gave usable outputs: built, from a cache, or there already.
const SUCCESSES: [u64; 4] = [0, 1, 2, 13];

impl Connection {
    pub async fn set_cores(&mut self, cores: usize) -> Result<(), EngineError> {
        const ERRORS_ONLY: u64 = 0;
        self.number(operation::SET_OPTIONS);
        self.number(0); // Keep the folders of failed builds.
        self.number(0); // Keep going after a failure.
        self.number(0); // Build if a cache fails.
        self.number(ERRORS_ONLY);
        self.number(1); // Builds at once.
        self.number(0); // Longest silence, without a limit.
        self.number(1); // Obsolete.
        self.number(ERRORS_ONLY); // Build output.
        self.number(0); // Obsolete.
        self.number(0); // Obsolete.
        self.count(cores);
        self.number(1); // Use caches.
        self.number(0); // Other settings, which are all in nix.conf.
        self.wait().await
    }

    /// Those of the paths that the store has after asking the caches for them.
    pub async fn fetch(&mut self, paths: &[StorePath]) -> Result<Vec<StorePath>, EngineError> {
        self.number(operation::QUERY_VALID_PATHS);
        self.paths(paths);
        self.number(1); // Ask the caches.
        self.wait().await?;
        let mut valid = Vec::new();
        for _ in 0..self.read_number().await? {
            let path = self.read_text().await?;
            let path = path.parse().map_err(|_| EngineError::Protocol(path))?;
            valid.push(path);
        }
        Ok(valid)
    }

    pub async fn build(
        &mut self,
        request: BuildRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<Outcome, EngineError> {
        const NORMAL_BUILD: u64 = 0;
        let recipe = request.recipe;
        self.number(operation::BUILD_DERIVATION);
        self.bytes(request.derivation.full().as_bytes());
        self.count(recipe.outputs.len());
        for output in &recipe.outputs {
            for field in [
                &output.name,
                &output.path,
                &output.hash_algorithm,
                &output.hash,
            ] {
                self.bytes(field);
            }
        }
        self.paths(request.inputs);
        self.bytes(&recipe.system);
        self.bytes(&recipe.builder);
        self.count(recipe.arguments.len());
        for argument in &recipe.arguments {
            self.bytes(argument);
        }
        self.count(recipe.environment.len());
        for (name, value) in &recipe.environment {
            self.bytes(name);
            self.bytes(value);
        }
        self.number(NORMAL_BUILD);
        match self.wait_with(log).await {
            Ok(()) => {}
            // Nix refuses this derivation, so another pod would not help.
            Err(EngineError::Daemon(reason)) => {
                return Ok(failed(&reason));
            }
            Err(error) => return Err(error),
        }
        let status = self.read_number().await?;
        // What follows is not needed, since each connection does only one thing.
        let reason = self.read_text().await?;
        Ok(if SUCCESSES.contains(&status) {
            Outcome::Built
        } else {
            failed(&reason)
        })
    }

    fn paths(&mut self, paths: &[StorePath]) {
        self.count(paths.len());
        for path in paths {
            self.bytes(path.full().as_bytes());
        }
    }
}

/// Without Nix's hint about `nix log`, which only works on the machine that built.
fn failed(reason: &str) -> Outcome {
    let reason = shorten_reason(reason);
    let hint = reason.rfind("\nFor full logs, run:");
    Outcome::Failed(reason[..hint.unwrap_or(reason.len())].into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_about_logs_is_left_out() {
        let reason = "exit code 7.\nLast 1 log lines:\n> no\nFor full logs, run:\n  \u{1b}[1mnix log /nix/store/x.drv\u{1b}[0m";
        let expected = "exit code 7.\nLast 1 log lines:\n> no".into();
        assert_eq!(failed(reason), Outcome::Failed(expected));
    }
}
