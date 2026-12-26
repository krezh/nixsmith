use std::collections::HashMap;

use super::*;

#[test]
fn a_replica_that_steps_down_has_nothing_left_to_do() {
    let targets = Targets {
        repos: ServedRepos::new(),
        hosts: HashMap::new(),
    };
    let published = Published {
        caches: Sender::new(ServedCaches::new()),
        cache_notes: Sender::new(CacheNotes::new()),
        repos: Sender::new(ServedRepos::new()),
        targets: Sender::new(Some(targets)),
        settings: Sender::new(Some(Resources::default())),
    };
    published.step_down();
    assert!(published.targets.borrow().is_none());
    assert!(published.settings.borrow().is_none());
}
