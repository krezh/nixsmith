use std::thread::available_parallelism;

const MIB: u64 = 1024 * 1024;
/// What one worker usually needs for a NixOS system.
const WORKER: u64 = 4 * 1024;
const MAX_WORKERS: u64 = 8;

/// How many workers to start, and how much memory each may use in MiB.
pub fn for_evaluation() -> (usize, u64) {
    let limit = std::env::var("MEMORY_LIMIT").ok();
    let limit = limit.and_then(|bytes| bytes.parse().ok());
    let processors = available_parallelism().map_or(1, |count| count.get() as u64);
    divide(limit, processors)
}

fn divide(limit: Option<u64>, processors: u64) -> (usize, u64) {
    let Some(limit) = limit else {
        return (1, WORKER);
    };
    // The rest is for Nix's own processes and the files they read.
    let usable = limit / MIB * 3 / 4;
    let workers = (usable / WORKER).clamp(1, processors.clamp(1, MAX_WORKERS));
    (workers as usize, usable / workers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_share_the_memory() {
        assert_eq!(divide(Some(16 * 1024 * MIB), 16), (3, 4096));
        assert_eq!(divide(Some(16 * 1024 * MIB), 2), (2, 6144));
        assert_eq!(divide(Some(1024 * MIB), 16), (1, 768));
        assert_eq!(divide(None, 16), (1, 4096));
    }
}
