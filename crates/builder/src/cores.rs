/// What one compiler usually needs at most.
const MEMORY_PER_CORE: u64 = 2 * 1024 * 1024 * 1024;
/// How many cores a build should at least have before others run next to it.
const CORES_PER_BUILD: usize = 4;
const MAX_BUILDS: usize = 8;

/// How many cores to use. With too little memory for each, builds fail or almost stand still.
pub fn usable_cores(cores: usize, memory: Option<u64>) -> usize {
    let enough_for = memory.map_or(usize::MAX, |memory| (memory / MEMORY_PER_CORE) as usize);
    cores.min(enough_for).max(1)
}

/// How many derivations to build at once.
pub fn parallel_builds(cores: usize) -> usize {
    cores.div_ceil(CORES_PER_BUILD).clamp(1, MAX_BUILDS)
}

/// How many cores a new build is told to use. One that runs alone gets all of them.
pub fn cores_for(cores: usize, running: usize) -> usize {
    (cores / (running + 1)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_core_has_enough_memory() {
        let gib = |number: u64| Some(number * 1024 * 1024 * 1024);
        let cores = [gib(1), gib(5), gib(16), gib(64), None].map(|m| usable_cores(8, m));
        assert_eq!(cores, [1, 2, 8, 8, 8]);
    }

    #[test]
    fn builds_share_the_cores() {
        assert_eq!([1, 4, 8, 16, 64].map(parallel_builds), [1, 1, 2, 4, 8]);
        assert_eq!([0, 1, 3].map(|running| cores_for(16, running)), [16, 8, 4]);
        assert_eq!(cores_for(1, 5), 1);
    }
}
