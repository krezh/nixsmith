use std::collections::{BTreeMap, BTreeSet, HashMap};

use nixsmith_core::views::{BuildState, BuildSummary, RefKind};
use nixsmith_core::words::{split_number, title};

use crate::day::Day;

/// A row in the list of builds.
#[derive(Clone, PartialEq)]
pub enum Entry {
    Build {
        build: Box<BuildSummary>,
        /// The newest build of the pull request that was merged with it.
        pull_request: Option<Box<BuildSummary>>,
    },
    /// Cancelled builds that follow each other.
    Cancelled {
        ids: Vec<i64>,
        started_at: i64,
        were_replaced: bool,
    },
}

impl Entry {
    pub fn key(&self) -> i64 {
        match self {
            Self::Build { build, .. } => build.id,
            // The oldest one stays the last when another is cancelled.
            Self::Cancelled { ids, .. } => -ids.last().copied().unwrap_or_default(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct DayOfBuilds {
    pub day: Day,
    /// Some time on that day.
    pub time: i64,
    pub entries: Vec<Entry>,
}

/// The newest day is first. `open` has the cancelled builds that someone wants to see.
pub fn days(builds: &[BuildSummary], open: &BTreeSet<i64>) -> Vec<DayOfBuilds> {
    let mut pull_requests: HashMap<&str, &BuildSummary> = HashMap::new();
    for build in builds {
        if let Some(number) = pull_request(build) {
            pull_requests.entry(number).or_insert(build);
        }
    }
    let titles: Vec<String> = builds.iter().map(title).collect();
    let merged = |index: usize| {
        let number = split_number(&titles[index]).1?;
        pull_request(&builds[index]).is_none().then_some(number)
    };
    let all_merged: BTreeSet<&str> = (0..builds.len()).filter_map(merged).collect();
    // Builds are in the order of their numbers, but one that is tried again starts later.
    let mut days: BTreeMap<Day, DayOfBuilds> = BTreeMap::new();
    for (index, build) in builds.iter().enumerate() {
        // It is next to the commit that it became.
        let is_merged = pull_request(build).is_some_and(|number| all_merged.contains(number));
        if is_merged && build.state == BuildState::NotAllowed {
            continue;
        }
        let day = Day::of(build.started_at);
        let on_day = days.entry(day).or_insert_with(|| DayOfBuilds {
            day,
            time: build.started_at,
            entries: Vec::new(),
        });
        let pull_request = merged(index).and_then(|number| pull_requests.get(number));
        on_day.entries.push(Entry::Build {
            build: Box::new(build.clone()),
            pull_request: pull_request.map(|build| Box::new((*build).clone())),
        });
    }
    let days = days.into_values().rev().map(|mut day| {
        day.entries = fold(day.entries, open);
        day
    });
    days.collect()
}

fn fold(entries: Vec<Entry>, open: &BTreeSet<i64>) -> Vec<Entry> {
    let cancelled = |entry: &Entry| match entry {
        Entry::Build { build, .. } if build.state == BuildState::Cancelled => {
            Some((**build).clone())
        }
        _ => None,
    };
    let mut folded = Vec::new();
    for group in entries.chunk_by(|a, b| cancelled(a).is_some() && cancelled(b).is_some()) {
        let builds: Vec<BuildSummary> = group.iter().filter_map(cancelled).collect();
        let is_open = builds.iter().any(|build| open.contains(&build.id));
        match builds.as_slice() {
            [first, _, ..] if !is_open => folded.push(Entry::Cancelled {
                ids: builds.iter().map(|build| build.id).collect(),
                started_at: first.started_at,
                were_replaced: builds.iter().all(was_replaced),
            }),
            _ => folded.extend_from_slice(group),
        }
    }
    folded
}

fn was_replaced(build: &BuildSummary) -> bool {
    let reason = build.reason.as_deref().unwrap_or_default();
    reason.contains("newer commit")
}

/// Its number, if the build belongs to a pull request and no branch.
fn pull_request(build: &BuildSummary) -> Option<&str> {
    let is_branch = build.refs.iter().any(|found| found.kind == RefKind::Branch);
    let found = build
        .refs
        .iter()
        .find(|found| found.kind == RefKind::PullRequest);
    found
        .filter(|_| !is_branch)
        .map(|found| found.name.as_str())
}
