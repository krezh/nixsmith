use std::io;

use rustix::process::{Resource, Rlimit, setrlimit};

/// What evix sets for its workers.
const IS_WORKER: &str = "EVIX_WORKER";

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("could not limit the memory")]
    Limit(#[from] io::Error),
    #[error(transparent)]
    Evix(#[from] evix::Error),
}

/// Does the work of a worker if this process is one, and then returns true. Has to come first in
/// a program that evaluates.
///
/// `memory` is the most that an output may need, in MiB. Without this limit the kernel would stop
/// the whole pod. With it, Nix first removes what it no longer needs, and only then gives up.
pub fn run_if_worker(memory: impl FnOnce() -> u64) -> Result<bool, WorkerError> {
    if std::env::var_os(IS_WORKER).is_none() {
        return Ok(false);
    }
    let limit = Some(memory().saturating_mul(1024 * 1024));
    let limit = Rlimit {
        current: limit,
        maximum: limit,
    };
    setrlimit(Resource::Data, limit).map_err(io::Error::from)?;
    Ok(evix::run_worker_if_requested()?)
}
