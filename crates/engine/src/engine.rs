use nixsmith_core::{Recipe, StorePath};

/// A problem with the engine itself, and not with what it builds.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("could not talk to nix-daemon")]
    Connection(#[from] std::io::Error),
    #[error("nix-daemon sent something unexpected: {0}")]
    Protocol(String),
    #[error("nix-daemon could not do it: {0}")]
    Daemon(String),
}

/// One derivation to build.
#[derive(Clone, Copy, Debug)]
pub struct BuildRequest<'a> {
    pub derivation: &'a StorePath,
    pub recipe: &'a Recipe,
    /// Every path it needs directly. They have to be in the store already.
    pub inputs: &'a [StorePath],
    /// How many processor cores the build is told to use.
    pub cores: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Built,
    /// The reason, as Nix gives it.
    Failed(String),
}

/// What builds derivations. Dropping a future cancels what it does.
pub trait Engine {
    /// Gets paths from the caches, with everything they refer to. Returns those that no cache
    /// has.
    fn fetch(
        &self,
        paths: &[StorePath],
    ) -> impl Future<Output = Result<Vec<StorePath>, EngineError>>;

    /// Calls `log` with each line that the build prints.
    fn build(
        &self,
        request: BuildRequest<'_>,
        log: &dyn Fn(&str),
    ) -> impl Future<Output = Result<Outcome, EngineError>>;
}
