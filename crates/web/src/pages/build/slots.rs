use std::collections::{BTreeMap, BTreeSet};

use leptos::prelude::*;

use crate::shown_state::Look;

/// What happens to something that is finished but still in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Someone reads its log, so it stays.
    Read,
    Settled,
}

/// The places for what is being built. What is built next takes the place of what is finished, so
/// that nothing else has to move.
#[derive(Clone, Copy)]
pub struct Slots {
    ended: RwSignal<BTreeMap<String, End>>,
    /// Those whose log someone has closed.
    closed: StoredValue<BTreeSet<String>>,
}

impl Slots {
    pub fn new() -> Self {
        Self {
            ended: RwSignal::new(BTreeMap::new()),
            closed: StoredValue::new(BTreeSet::new()),
        }
    }

    pub fn end(self, key: &str, end: End) {
        if self
            .ended
            .try_with_untracked(|ended| ended.get(key) == Some(&end))
            == Some(false)
        {
            self.ended.update(|ended| {
                ended.insert(key.to_owned(), end);
            });
        }
    }

    pub fn is_closed(self, key: &str) -> bool {
        self.closed.with_value(|closed| closed.contains(key))
    }

    pub fn set_open(self, key: &str, is_open: bool) {
        self.closed.update_value(|closed| {
            match is_open {
                true => closed.remove(key),
                false => closed.insert(key.to_owned()),
            };
        });
    }

    /// Who has a place after `before`. Those that are new have to wait while the end of another one
    /// is still shown.
    pub fn fill<'a>(
        self,
        before: &[String],
        all: impl Iterator<Item = (&'a str, Look)>,
    ) -> Vec<String> {
        let looks: Vec<(&str, Look)> = all.collect();
        self.forget(&looks);
        let ended = self.ended.read();
        let by_key: BTreeMap<&str, Look> = looks.iter().copied().collect();
        let look = |key: &String| by_key.get(key.as_str()).copied();
        let stays = |key: &String| match look(key) {
            Some(Look::Running) => true,
            Some(Look::Done) => ended.get(key) != Some(&End::Settled),
            _ => false,
        };
        let is_ending = |key: &&String| look(key) == Some(Look::Done) && !ended.contains_key(*key);
        let ending = before.iter().filter(is_ending).count();
        let free = before.iter().filter(|key| !stays(key)).count();
        let new = looks.iter().filter(|(_, look)| *look == Look::Running);
        let new = new.map(|(key, _)| (*key).to_owned());
        let mut new: Vec<String> = new.filter(|key| !before.contains(key)).collect();
        let held = ending.min(new.len().saturating_sub(free));
        new.truncate(new.len() - held);
        let mut new = new.into_iter();
        let mut filled = Vec::new();
        for key in before {
            if stays(key) {
                filled.push(key.clone());
            } else if let Some(next) = new.next() {
                if self.is_closed(key) {
                    self.set_open(&next, false);
                }
                filled.push(next);
            }
        }
        filled.extend(new);
        filled
    }

    /// What is built again can end again.
    fn forget(self, looks: &[(&str, Look)]) {
        let running = looks.iter().filter(|(_, look)| *look == Look::Running);
        let again: Vec<&str> = running.map(|(key, _)| *key).collect();
        let is_again = |key: &String| again.contains(&key.as_str());
        if self
            .ended
            .with_untracked(|ended| ended.keys().any(is_again))
        {
            self.ended
                .update(|ended| ended.retain(|key, _| !is_again(key)));
        }
    }
}
