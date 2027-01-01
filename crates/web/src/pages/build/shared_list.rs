use nixsmith_core::views::{BuildDetails, DerivationDetails, WorkState};

use super::outputs::{Kind, named};
use super::slots::Slots;
use crate::shown_state::{Look, Shown as _};

/// How many of those that wait are always shown.
const NEXT: usize = 6;

/// A derivation that several outputs need.
#[derive(Clone, PartialEq)]
pub struct Shared {
    pub details: DerivationDetails,
    /// The names of those outputs, systems first.
    pub needed_by: Vec<String>,
}

impl Shared {
    pub fn look(&self) -> Look {
        self.details.state.shown().0
    }
}

pub fn shared_list(details: &BuildDetails) -> Vec<Shared> {
    let outputs: Vec<(usize, String)> = named(details)
        .into_iter()
        .map(|output| (place(output.kind), output.name))
        .collect();
    let all = details.shared_derivations.iter();
    let all = all.map(|shared| {
        let needed_by = shared.needed_by.iter();
        let needed_by = needed_by.filter_map(|index| outputs.get(usize::try_from(*index).ok()?));
        let mut needed_by: Vec<&(usize, String)> = needed_by.collect();
        needed_by.sort_by_key(|(place, _)| *place);
        Shared {
            details: shared.details.clone(),
            needed_by: needed_by
                .into_iter()
                .map(|(_, name)| name.clone())
                .collect(),
        }
    });
    all.collect()
}

fn place(kind: Kind) -> usize {
    let found = Kind::ALL.iter().position(|other| *other == kind);
    found.unwrap_or(Kind::ALL.len())
}

/// The derivations in each part of the plate.
#[derive(Clone, Default, PartialEq)]
pub struct Parts {
    pub failed: Vec<String>,
    pub busy: Vec<String>,
    pub next: Vec<String>,
    pub waiting: Vec<String>,
    pub not_built: Vec<String>,
    pub built: Vec<String>,
}

impl Parts {
    pub fn next(before: &Self, all: &[Shared], slots: Slots) -> Self {
        let keys = all
            .iter()
            .map(|shared| (shared.details.derivation.as_str(), shared.look()));
        let busy = slots.fill(&before.busy, keys);
        let with = |is_wanted: fn(WorkState) -> bool| {
            let all = all
                .iter()
                .filter(move |shared| is_wanted(shared.details.state));
            all.map(|shared| &shared.details.derivation)
        };
        let is_free = |key: &&String| !busy.contains(key);
        // What just started can still have to wait for its place.
        let still = with(|state| matches!(state, WorkState::Waiting | WorkState::Building));
        let still: Vec<&String> = still.filter(is_free).collect();
        let mut new = with(|state| state == WorkState::Waiting);
        let mut new = new.by_ref().filter(|key| !before.next.contains(key));
        let mut next: Vec<String> = Vec::new();
        for key in &before.next {
            match still.contains(&key) {
                true => next.push(key.clone()),
                false => next.extend(new.next().cloned()),
            }
        }
        let room = NEXT.saturating_sub(next.len());
        next.extend(new.take(room).cloned());
        let waiting = with(|state| state == WorkState::Waiting);
        let waiting = waiting.filter(|key| !next.contains(key)).cloned().collect();
        let not_built = with(|state| {
            use WorkState::{Cancelled, DependencyFailed, Skipped};
            matches!(state, DependencyFailed | Cancelled | Skipped)
        });
        Self {
            failed: with(|state| state == WorkState::Failed).cloned().collect(),
            not_built: not_built.cloned().collect(),
            built: with(|state| state == WorkState::Succeeded)
                .filter(is_free)
                .cloned()
                .collect(),
            waiting,
            next,
            busy,
        }
    }
}

/// How many there are that the server does not send.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Hidden {
    pub waiting: u64,
    pub not_built: u64,
    pub built: u64,
}

impl Hidden {
    pub fn of(details: &BuildDetails) -> Self {
        let count = |is_wanted: fn(WorkState) -> bool| {
            let all = details.shared_derivations.iter();
            all.filter(|shared| is_wanted(shared.details.state)).count() as u64
        };
        let sent = details.shared_derivations.len() as u64;
        let all = details.shared.total.saturating_sub(sent);
        let built = count(|state| state == WorkState::Succeeded);
        let built = details.shared.succeeded.saturating_sub(built);
        let failed = count(|s| matches!(s, WorkState::Failed | WorkState::DependencyFailed));
        let failed = details.shared.failed.saturating_sub(failed);
        let rest = all.saturating_sub(built + failed);
        match details.build.finished_at {
            Some(_) => Self {
                waiting: 0,
                not_built: failed + rest,
                built,
            },
            None => Self {
                waiting: rest,
                not_built: failed,
                built,
            },
        }
    }
}
