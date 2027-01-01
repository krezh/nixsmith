use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::views::{BuildPage, BuildSummary};

use crate::api;

/// Builds that do not fit on the first page. Only that one is live.
#[derive(Clone, Copy)]
pub struct Older {
    pub builds: RwSignal<BTreeMap<i64, BuildSummary>>,
    /// Where the next page starts, once one was added.
    pub next: RwSignal<Option<Option<i64>>>,
    /// All that are older than this one are here, down to `next`.
    start: StoredValue<Option<i64>>,
    /// Counts how often everything was forgotten, since answers to earlier questions can still
    /// arrive after that.
    round: StoredValue<u32>,
}

impl Older {
    pub fn new() -> Self {
        Self {
            builds: RwSignal::new(BTreeMap::new()),
            next: RwSignal::new(None),
            start: StoredValue::new(None),
            round: StoredValue::new(0),
        }
    }

    pub fn forget(self) {
        self.round.update_value(|round| *round += 1);
        self.start.set_value(None);
        self.builds.set(BTreeMap::new());
        self.next.set(None);
    }

    /// Adds the page after a build.
    pub fn add(self, query: String, before: i64) {
        self.start.update_value(|start| {
            start.get_or_insert(before);
        });
        let round = self.round.get_value();
        spawn_local(async move {
            if let Some(next) = self.read(round, &query, before).await {
                self.next.try_set(Some(next));
            }
        });
    }

    /// Adds the builds that new ones have moved from the first page, which now ends at `first`.
    pub fn fill(self, query: String, first: i64) {
        let Some(start) = self.start.get_value().filter(|start| *start < first) else {
            return;
        };
        self.start.set_value(Some(first));
        let round = self.round.get_value();
        spawn_local(async move {
            let mut before = first;
            while before > start {
                match self.read(round, &query, before).await {
                    Some(Some(next)) => before = next,
                    Some(None) => break,
                    None => {
                        // The next change tries again.
                        if self.round.try_get_value() == Some(round) {
                            self.start.set_value(Some(start));
                        }
                        break;
                    }
                }
            }
        });
    }

    /// Returns where the page after this one starts. Nothing if there was no answer, or if it is
    /// not wanted any more.
    async fn read(self, round: u32, query: &str, before: i64) -> Option<Option<i64>> {
        let page = api::read(&format!("builds?{query}&before={before}")).await;
        let page: BuildPage = page.ok()?;
        if self.round.try_get_value() != Some(round) {
            return None;
        }
        let builds = page.builds.into_iter().map(|build| (build.id, build));
        self.builds.try_update(|all| all.extend(builds));
        Some(page.next)
    }
}
