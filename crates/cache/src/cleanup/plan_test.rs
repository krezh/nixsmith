use std::collections::HashSet;

use nixsmith_store::{PathHash, ScopeId, ScopeOwner, StoredPath};

use super::*;

const MAIN: ScopeId = ScopeId(1);
/// A pull request of the same cache.
const UNTRUSTED: ScopeId = ScopeId(2);
const OTHER: ScopeId = ScopeId(3);
const DAY: i64 = 24 * 60 * 60 * 1_000_000;

fn hash(name: u8) -> PathHash {
    [name; 32]
}

/// Each path is a letter, with a file of 10 bytes that was used some days ago.
#[derive(Default)]
struct Example(StoredContents);

impl Example {
    fn new() -> Self {
        let owner = |cache: &str, is_trusted| ScopeOwner {
            cache: CacheName(cache.into()),
            is_trusted,
            is_closed: false,
        };
        Self(StoredContents {
            now: 1000 * DAY,
            scopes: HashMap::from([
                (MAIN, owner("main", true)),
                (UNTRUSTED, owner("main", false)),
                (OTHER, owner("other", true)),
            ]),
            ..StoredContents::default()
        })
    }

    fn path(mut self, scope: ScopeId, name: u8, days: i64, references: &[u8]) -> Self {
        let object = u128::from(name);
        self.0.paths.push(StoredPath {
            id: self.0.paths.len() as i64,
            scope: Some(scope),
            hash: hash(name),
            references: references.iter().copied().map(hash).collect(),
            file: Some(StoredFile {
                object: ObjectId(uuid::Uuid::from_u128(object)),
                size: 10,
                last_needed: self.0.now - days * DAY,
            }),
        });
        self
    }

    fn main(self, name: u8, days: i64, references: &[u8]) -> Self {
        self.path(MAIN, name, days, references)
    }

    fn without_file(mut self) -> Self {
        self.0.paths.last_mut().unwrap().file = None;
        self
    }

    fn keep(mut self, scope: ScopeId, name: u8) -> Self {
        self.0.kept.push((scope, hash(name)));
        self
    }

    fn remember(mut self, name: u8) -> Self {
        self.0.remembered.push((MAIN, hash(name)));
        self
    }

    /// What goes from which cache, in order.
    fn removed(&self, plan: &CleanupPlan) -> String {
        let names = plan.remove.iter().map(|path| self.name(path.id));
        names.collect()
    }

    fn name(&self, id: i64) -> char {
        char::from(self.0.paths[id as usize].hash[0])
    }

    fn plan(&self, limits: &[(&str, Retention)]) -> CleanupPlan {
        let limits = limits.iter();
        let limits = limits.map(|(name, limit)| (CacheName((*name).into()), *limit));
        plan(&self.0, &limits.collect())
    }
}

fn days(days: u64) -> Retention {
    Retention {
        max_age: Some(Duration::from_secs(days * 24 * 60 * 60)),
        max_size: None,
    }
}

fn bytes(bytes: u64) -> Retention {
    Retention {
        max_age: None,
        max_size: Some(bytes),
    }
}

#[test]
fn old_paths_go_unless_something_kept_needs_them() {
    let example = Example::new()
        .main(b'a', 90, b"b")
        .main(b'b', 90, b"c")
        .main(b'c', 90, &[])
        .main(b'x', 90, b"yc")
        .main(b'y', 90, &[])
        .main(b'n', 10, &[])
        .keep(MAIN, b'a');
    let plan = example.plan(&[("main", days(30))]);
    assert_eq!(example.removed(&plan), "xy");
    assert_eq!(plan.forget.len(), 2);
    assert_eq!(example.plan(&[]).remove, []);
}

#[test]
fn using_a_path_uses_what_it_needs() {
    // Nix does not ask for `b` again if it has it already.
    let example = Example::new()
        .main(b'a', 2, b"b")
        .main(b'b', 90, &[])
        .main(b'c', 50, &[]);
    let removed = |limits| example.removed(&example.plan(&[("main", limits)]));
    assert_eq!(removed(days(30)), "c");
    // Also when there is too much, what was unused for the longest goes first.
    assert_eq!(removed(bytes(29)), "c");
    assert_eq!(removed(bytes(19)), "ca");
    assert_eq!(removed(bytes(9)), "cab");
}

#[test]
fn nothing_goes_that_was_used_today() {
    let example = Example::new().main(b'a', 0, &[]).main(b'b', 2, &[]);
    let limits = Retention {
        max_age: Some(Duration::from_secs(3600)),
        max_size: Some(1),
    };
    let plan = example.plan(&[("main", limits)]);
    assert_eq!(example.removed(&plan), "b");
}

#[test]
fn what_is_kept_counts_towards_the_size() {
    let example = Example::new()
        .main(b'k', 90, &[])
        .main(b'a', 5, &[])
        .main(b'b', 4, &[])
        .keep(MAIN, b'k');
    let removed = |size| example.removed(&example.plan(&[("main", bytes(size))]));
    assert_eq!(removed(30), "");
    assert_eq!(removed(20), "a");
    assert_eq!(removed(5), "ab");
}

#[test]
fn a_file_counts_once() {
    // The same contents under two scopes of one cache.
    let example = Example::new()
        .main(b'a', 9, &[])
        .path(UNTRUSTED, b'a', 9, &[])
        .main(b'b', 5, &[]);
    let removed = |size| example.removed(&example.plan(&[("main", bytes(size))]));
    assert_eq!(removed(20), "");
    // Only removing both of them frees something.
    assert_eq!(removed(19), "aa");
}

#[test]
fn a_pull_request_needs_trusted_results() {
    let example = Example::new()
        .path(UNTRUSTED, b'p', 90, b"a")
        .main(b'a', 90, &[])
        .main(b'b', 90, &[])
        .keep(UNTRUSTED, b'p');
    let plan = example.plan(&[("main", days(30))]);
    assert_eq!(example.removed(&plan), "b");
}

#[test]
fn results_of_a_closed_pull_request_go_without_any_limit() {
    let mut example = Example::new()
        .path(UNTRUSTED, b'p', 9, b"q")
        .path(UNTRUSTED, b'q', 90, &[])
        .path(UNTRUSTED, b'n', 1, &[])
        .main(b'a', 90, &[]);
    let removed = |example: &Example| example.removed(&example.plan(&[]));
    assert_eq!(removed(&example), "");
    let scope = example.0.scopes.get_mut(&UNTRUSTED).unwrap();
    scope.is_closed = true;
    assert_eq!(removed(&example), "pq");
}

#[test]
fn a_cache_can_be_the_upstream_of_another_one() {
    // Nothing is removed from the other cache, which has no limits.
    let example = Example::new()
        .path(OTHER, b'o', 90, b"a")
        .main(b'a', 90, b"b")
        .main(b'b', 90, &[])
        .main(b'c', 90, &[]);
    let plan = example.plan(&[("main", days(30))]);
    assert_eq!(example.removed(&plan), "c");
    let plan = example.plan(&[("main", days(30)), ("other", days(30))]);
    // What needs something goes before it, also across caches.
    let order = example.removed(&plan);
    let place = |name| order.find(name).unwrap();
    assert!(
        place('o') < place('a') && place('a') < place('b'),
        "{order}"
    );
    assert_eq!(order.len(), 4);
}

#[test]
fn something_else_goes_if_another_cache_needs_the_oldest() {
    let example = Example::new()
        .path(OTHER, b'o', 90, b"a")
        .main(b'a', 90, b"b")
        .main(b'b', 90, &[])
        .main(b'c', 50, &[])
        .main(b'd', 40, &[]);
    let removed = |size| example.removed(&example.plan(&[("main", bytes(size))]));
    assert_eq!(removed(40), "");
    assert_eq!(removed(30), "c");
    assert_eq!(removed(10), "cd");
}

#[test]
fn sizes_are_known_for_as_long_as_the_history_needs_them() {
    let example = Example::new()
        .main(b'a', 90, b"b")
        .main(b'b', 90, &[])
        .main(b'x', 90, &[])
        .main(b'y', 90, &[])
        .without_file()
        .remember(b'a');
    let plan = example.plan(&[("main", days(30))]);
    assert_eq!(example.removed(&plan).len(), 3);
    let forgotten: HashSet<char> = plan.forget.iter().map(|id| example.name(*id)).collect();
    assert_eq!(forgotten, HashSet::from(['x', 'y']));
}

/// Numbers that look random, and are the same every time.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

#[test]
fn nothing_that_stays_misses_what_it_needs() {
    let mut removed = 0;
    for seed in 1_u64..3000 {
        let mut numbers = Numbers(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut example = Example::new();
        for name in 1..40 {
            let scope = [MAIN, MAIN, UNTRUSTED, OTHER][numbers.below(4) as usize];
            let amount = if name == 1 { 0 } else { numbers.below(4) };
            let references = (0..amount).map(|_| 1 + numbers.below(name - 1) as u8);
            let references: Vec<u8> = references.collect();
            let age = numbers.below(60) as i64;
            example = example.path(scope, name as u8, age, &references);
            if numbers.below(10) == 0 {
                example = example.keep(scope, name as u8);
            }
        }
        let limits = Retention {
            max_age: Some(Duration::from_secs(numbers.below(60) * 24 * 60 * 60)),
            max_size: Some(numbers.below(300)),
        };
        let plan = example.plan(&[("main", limits), ("other", days(numbers.below(60)))]);

        let paths = &example.0.paths;
        let gone: Vec<i64> = plan.remove.iter().map(|path| path.id).collect();
        let place = |id: i64| gone.iter().position(|other| *other == id);
        removed += gone.len();
        for path in paths {
            let is_kept = example.0.kept.contains(&(path.scope.unwrap(), path.hash));
            assert!(!is_kept || place(path.id).is_none(), "seed {seed}");
            // Each hash is there once in these examples, so there is only one place to find it.
            for reference in &path.references {
                let needed = paths.iter().find(|p| p.hash == *reference).unwrap();
                let is_visible = needed.scope != Some(UNTRUSTED) || path.scope == Some(UNTRUSTED);
                match (place(path.id), place(needed.id)) {
                    (None, Some(_)) => assert!(!is_visible, "seed {seed}"),
                    // Stopping after any path leaves everything complete too.
                    (Some(path), Some(needed)) => assert!(!is_visible || path < needed),
                    _ => {}
                }
            }
        }
    }
    assert!(removed > 10_000, "{removed}");
}
