use std::thread::available_parallelism;

use nixsmith_eval::WorkerMemory;

const MIB: u64 = 1024 * 1024;
/// What one worker needs at most for a usual NixOS system.
const WORKER: u64 = 4 * 1024;
const MAX_WORKERS: u64 = 8;
/// A worker that used this much starts again, because evix only checks between two outputs.
const RESTART: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resources {
    pub workers: usize,
    pub memory: WorkerMemory,
}

/// How many workers to start, and how much memory each may use.
pub fn for_evaluation() -> Resources {
    let limit = std::env::var("MEMORY_LIMIT").ok();
    let limit = limit.and_then(|bytes| bytes.parse().ok());
    let processors = available_parallelism().map_or(1, |count| count.get() as u64);
    divide(limit, processors)
}

fn divide(limit: Option<u64>, processors: u64) -> Resources {
    let (workers, limit) = match limit {
        Some(limit) => {
            // The rest is for Nix's own processes and the files they read.
            let usable = limit / MIB * 3 / 4;
            let workers = (usable / WORKER).clamp(1, processors.clamp(1, MAX_WORKERS));
            (workers, usable / workers)
        }
        None => (1, WORKER),
    };
    Resources {
        workers: workers as usize,
        memory: WorkerMemory {
            restart: RESTART.min(limit / 2),
            limit,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_share_the_memory() {
        let divide = |limit: Option<u64>, processors| {
            let Resources { workers, memory } = divide(limit.map(|mib| mib * MIB), processors);
            (workers, memory.restart, memory.limit)
        };
        assert_eq!(divide(Some(16 * 1024), 16), (3, 1500, 4096));
        assert_eq!(divide(Some(16 * 1024), 2), (2, 1500, 6144));
        assert_eq!(divide(Some(1024), 16), (1, 384, 768));
        assert_eq!(divide(None, 16), (1, 1500, 4096));
    }
}
