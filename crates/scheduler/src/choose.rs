use std::cmp::Reverse;
use std::collections::HashMap;

/// Something that needs a pod and could start now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate<W> {
    pub work: W,
    /// The Repository resource whose limit it counts towards.
    pub repo: String,
    /// The oldest build that waits for it. Builds are numbered in the order they were made.
    pub build: i64,
    pub waiting_builds: i64,
}

/// How many pods may run at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub total: usize,
    /// For the repos that have one.
    pub per_repo: HashMap<String, usize>,
}

/// Picks what starts now. Older builds go first, and within a build what more builds wait for.
///
/// `running` has the number of pods per repo.
pub fn choose<W>(
    mut candidates: Vec<Candidate<W>>,
    mut running: HashMap<String, usize>,
    limits: &Limits,
) -> Vec<W> {
    candidates.sort_by_key(|c| (c.build, Reverse(c.waiting_builds)));
    let mut total: usize = running.values().sum();
    let mut chosen = Vec::new();
    for candidate in candidates {
        if total >= limits.total {
            break;
        }
        let limit = limits.per_repo.get(&candidate.repo);
        let used = running.entry(candidate.repo).or_default();
        // A repo at its limit does not hold up the others.
        if limit.is_some_and(|limit| *used >= *limit) {
            continue;
        }
        *used += 1;
        total += 1;
        chosen.push(candidate.work);
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        work: &'static str,
        repo: &str,
        build: i64,
        waiting_builds: i64,
    ) -> Candidate<&'static str> {
        Candidate {
            work,
            repo: repo.into(),
            build,
            waiting_builds,
        }
    }

    fn limits(total: usize, per_repo: &[(&str, usize)]) -> Limits {
        let per_repo = per_repo
            .iter()
            .map(|(repo, limit)| (repo.to_string(), *limit));
        Limits {
            total,
            per_repo: per_repo.collect(),
        }
    }

    #[test]
    fn older_builds_and_what_more_builds_need_go_first() {
        let candidates = vec![
            candidate("new", "a", 2, 9),
            candidate("old", "a", 1, 1),
            candidate("old and wanted", "a", 1, 2),
        ];
        let chosen = choose(candidates, HashMap::new(), &limits(2, &[]));
        assert_eq!(chosen, ["old and wanted", "old"]);
    }

    #[test]
    fn a_repo_at_its_limit_does_not_hold_up_others() {
        let candidates = vec![
            candidate("a1", "a", 1, 1),
            candidate("a2", "a", 1, 1),
            candidate("b", "b", 2, 1),
        ];
        let running = HashMap::from([("a".to_string(), 1)]);
        let chosen = choose(candidates, running, &limits(10, &[("a", 2)]));
        assert_eq!(chosen, ["a1", "b"]);
    }

    #[test]
    fn running_pods_count_towards_the_total() {
        let running = HashMap::from([("b".to_string(), 3)]);
        let chosen = choose(vec![candidate("a", "a", 1, 1)], running, &limits(3, &[]));
        assert!(chosen.is_empty());
    }
}
