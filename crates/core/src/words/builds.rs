//! What the lists and the build's own page say about a build.

use super::amounts::{ago, count, duration, sentence};
use crate::views::{BuildRef, BuildState, BuildSummary, RefKind};

pub fn title(build: &BuildSummary) -> String {
    let title = build.title.clone().filter(|title| !title.is_empty());
    title.unwrap_or_else(|| format!("Commit {}", short_commit(build)))
}

pub fn short_commit(build: &BuildSummary) -> &str {
    build.commit.get(..7).unwrap_or(&build.commit)
}

/// The branch or pull request that still points to the build, if there is one.
fn main_ref(build: &BuildSummary) -> Option<&BuildRef> {
    let current = build.refs.iter().find(|r| r.is_current);
    current.or(build.refs.first())
}

pub fn from(build: &BuildSummary) -> String {
    match (main_ref(build), &build.started_by) {
        (Some(found), _) => match (found.kind, &found.author) {
            (RefKind::Branch, _) => found.name.clone(),
            (RefKind::PullRequest, Some(author)) => format!("PR #{} by {author}", found.name),
            (RefKind::PullRequest, None) => format!("PR #{}", found.name),
        },
        (None, Some(person)) => format!("Started by {person}"),
        (None, None) => String::new(),
    }
}

/// Goes after the commit, such as ` on main, pushed by alex`.
pub fn origin(build: &BuildSummary) -> String {
    let found = main_ref(build);
    let place = found.map(|found| match found.kind {
        RefKind::Branch => format!(" on {}", found.name),
        RefKind::PullRequest => format!(" in PR #{}", found.name),
    });
    let author = found.and_then(|found| found.author.as_ref().map(|author| (found.kind, author)));
    let person = match (&build.started_by, author) {
        (Some(person), _) => format!(", started by {person}"),
        (None, Some((RefKind::Branch, author))) => format!(", pushed by {author}"),
        (None, Some((RefKind::PullRequest, author))) => format!(" by {author}"),
        (None, None) => String::new(),
    };
    place.unwrap_or_default() + &person
}

/// The small text below a build in the list of its repo.
pub fn outcome(build: &BuildSummary) -> String {
    let outputs = &build.outputs;
    let reason = build.reason.as_deref().map(first_line);
    match build.state {
        BuildState::Queued => "Waiting for a free pod".into(),
        BuildState::Evaluating => "Reading the flake".into(),
        BuildState::Building if outputs.total == 0 => "Reading the flake".into(),
        BuildState::Building => built_so_far(build),
        BuildState::Succeeded => match (outputs.total, outputs.in_cache) {
            (0, _) => "Nothing to build".into(),
            (total, cached) if cached >= total => {
                format!("{}, all from the cache", count(total, "output"))
            }
            (total, 0) => count(total, "output"),
            (total, cached) => format!("{}, {cached} from the cache", count(total, "output")),
        },
        BuildState::Failed if outputs.failed > 0 => format!(
            "{} of {} failed",
            outputs.failed,
            count(outputs.total, "output")
        ),
        BuildState::Failed => reason.unwrap_or_else(|| "The flake could not be evaluated".into()),
        BuildState::Cancelled => reason.unwrap_or_default(),
        BuildState::NotAllowed => reason.unwrap_or_else(|| "Its author may not build".into()),
    }
}

/// Such as `39 of 43 outputs built, 1 failed`.
pub fn built_so_far(build: &BuildSummary) -> String {
    let outputs = &build.outputs;
    let built = format!(
        "{} of {} built",
        outputs.succeeded,
        count(outputs.total, "output")
    );
    match outputs.failed {
        0 => built,
        failed => format!("{built}, {failed} failed"),
    }
}

/// The last column in the list of builds.
pub fn time(build: &BuildSummary, now: i64) -> String {
    match build.state {
        BuildState::Queued => "queued".into(),
        BuildState::NotAllowed => String::new(),
        _ => duration(build.finished_at.unwrap_or(now) - build.started_at),
    }
}

/// How a repo's newest build is doing, and since when.
pub fn newest(build: &BuildSummary, now: i64) -> String {
    let outputs = &build.outputs;
    let Some(finished) = build.finished_at else {
        let progress = match (build.state, outputs.total) {
            (BuildState::Building, 1..) => {
                format!(
                    "{} of {}",
                    outputs.succeeded,
                    count(outputs.total, "output")
                )
            }
            _ => outcome(build),
        };
        return format!(
            "{progress}, started {} ago",
            duration(now - build.started_at)
        );
    };
    let result = match build.state {
        BuildState::Succeeded if outputs.total > 0 && outputs.in_cache < outputs.total => format!(
            "{} in {}",
            count(outputs.total, "output"),
            duration(finished - build.started_at)
        ),
        _ => outcome(build),
    };
    format!("{result}, {}", ago(now - finished))
}

/// The end of the text at the top of a build, after `pushed by alex`.
pub fn summary(build: &BuildSummary, now: i64) -> String {
    let length = duration(build.finished_at.unwrap_or(now) - build.started_at);
    let is_empty = build.outputs.total == 0;
    if build.state == BuildState::Failed && is_empty {
        return format!(", failed after {length}");
    }
    // The page itself says that there was nothing to build.
    if build.state == BuildState::Succeeded && is_empty {
        return String::new();
    }
    let text = match build.state {
        BuildState::Queued => "Waiting for a free pod".into(),
        BuildState::Evaluating => format!("Reading the flake, running for {length}"),
        BuildState::Building => format!("{}, running for {length}", built_so_far(build)),
        BuildState::Succeeded => format!("{}, in {length}", outcome(build)),
        BuildState::Failed => format!("{}, in {length}", built_so_far(build)),
        BuildState::Cancelled | BuildState::NotAllowed => outcome(build),
    };
    format!(". {text}")
}

/// How much of the bar is full, in percent.
pub fn percent(build: &BuildSummary) -> Option<u64> {
    let outputs = &build.outputs;
    let done = outputs.succeeded + outputs.failed + outputs.skipped;
    let is_building = build.state == BuildState::Building;
    (is_building && outputs.total > 0).then(|| done.min(outputs.total) * 100 / outputs.total)
}

/// The first line that tells something. Nix can put a stack trace before the actual error, which
/// may have lost its start.
pub fn first_line(reason: &str) -> String {
    let mut lines = reason.lines().map(str::trim);
    let first = lines.next().unwrap_or_default();
    let has_trace = first == "error:" || first.starts_with('…');
    let error = lines.find(|line| has_trace && line.starts_with("error: "));
    sentence(error.unwrap_or(first))
}

#[cfg(test)]
#[path = "builds_test.rs"]
mod tests;
