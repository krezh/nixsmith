use nixsmith_core::views::{BuildState, BuildSummary, WorkState};
use nixsmith_core::words::{NAMES, count, duration, failure, outcome, output_names, several};
use nixsmith_core::{CommitStatus, StatusState, percent_encode};
use nixsmith_store::{CommitResult, FirstOutputs, OutputResult};

/// GitHub refuses longer ones.
const MAX_DESCRIPTION: usize = 140;

/// What the git host should show for a commit, with the overall result first.
///
/// Leaves out how far a build is, because hosts limit how many statuses a commit can have.
pub fn wanted(result: &CommitResult, public_url: &str) -> Vec<CommitStatus> {
    let page = format!("{public_url}/builds/{}", result.build.id);
    let mut statuses = vec![overall(result, &page)];
    let outputs = result.outputs.iter();
    statuses.extend(outputs.map(|output| of_output(output, &page)));
    let gone = result.sent.iter().filter_map(|sent| {
        let name = sent.output.as_deref()?;
        let is_known = result.outputs.iter().any(|known| known.attribute == name);
        (!is_known).then(|| of_missing(name, &result.build, &page))
    });
    statuses.extend(gone);
    statuses
}

fn overall(result: &CommitResult, page: &str) -> CommitStatus {
    let build = &result.build;
    let (state, text) = match build.state {
        BuildState::Building if build.outputs.total > 0 => (StatusState::Pending, building(result)),
        BuildState::Queued | BuildState::Evaluating | BuildState::Building => {
            (StatusState::Pending, outcome(build))
        }
        BuildState::Succeeded => (StatusState::Success, success(result)),
        BuildState::Failed => (StatusState::Failure, failed(result)),
        BuildState::Cancelled => (StatusState::Error, cancelled(build.reason.as_deref())),
        BuildState::NotAllowed => (StatusState::Error, format!("Not built: {}", outcome(build))),
    };
    status(None, state, &text, page.into())
}

/// Names what is built already too, since the text is not sent again for each output.
fn building(result: &CommitResult) -> String {
    match &result.to_build {
        Some(outputs) if outputs.total > 0 => {
            let names = named(outputs);
            format!("Building {names}{}", from_cache(&result.build))
        }
        _ => format!("Building {}", count(result.build.outputs.total, "output")),
    }
}

fn success(result: &CommitResult) -> String {
    let build = &result.build;
    if result.built.total == 0 {
        return outcome(build);
    }
    let names = named(&result.built);
    let length = build
        .finished_at
        .map(|end| duration(end - build.started_at));
    let length = length.map_or_else(String::new, |length| format!(" in {length}"));
    format!("Built {names}{length}{}", from_cache(build))
}

fn failed(result: &CommitResult) -> String {
    let total = result.build.outputs.failed;
    let mut failed: Vec<_> = result.outputs.iter().filter(|o| has_failed(o)).collect();
    if failed.is_empty() {
        return outcome(&result.build);
    }
    // What failed itself comes before what needs it.
    failed.sort_by_key(|output| output.state == WorkState::DependencyFailed);
    let first = failed.iter().take(NAMES);
    let names = named(&FirstOutputs {
        first: first.map(|output| output.attribute.clone()).collect(),
        total,
    });
    let others = match total.saturating_sub(failed.len() as u64) {
        0 => String::new(),
        others => format!(", {others} of them not listed here"),
    };
    let built = match result.built.total {
        0 => String::new(),
        _ => format!(", built {}", named(&result.built)),
    };
    format!("{names} failed{others}{built}{}", from_cache(&result.build))
}

fn named(outputs: &FirstOutputs) -> String {
    let total = usize::try_from(outputs.total).unwrap_or(usize::MAX);
    several(&output_names(&outputs.first), total)
}

fn from_cache(build: &BuildSummary) -> String {
    match build.outputs.in_cache {
        0 => String::new(),
        cached => format!(", {cached} from the cache"),
    }
}

fn cancelled(reason: Option<&str>) -> String {
    match reason {
        Some(reason) if reason.starts_with("Cancelled") => reason.into(),
        Some(reason) => format!("Cancelled: {reason}"),
        None => "Cancelled".into(),
    }
}

fn has_failed(output: &OutputResult) -> bool {
    matches!(
        output.state,
        WorkState::Failed | WorkState::DependencyFailed
    )
}

fn of_output(output: &OutputResult, page: &str) -> CommitStatus {
    let (state, text) = match output.state {
        WorkState::Waiting | WorkState::Building => (StatusState::Pending, "Building again".into()),
        WorkState::Succeeded => (StatusState::Success, "Built".into()),
        WorkState::Failed | WorkState::DependencyFailed => {
            let reason = output.reason.as_deref().map(failure);
            let reason = reason.filter(|reason| !reason.is_empty());
            (
                StatusState::Failure,
                reason.unwrap_or_else(|| "Failed".into()),
            )
        }
        WorkState::Cancelled => (StatusState::Error, "Cancelled".into()),
        WorkState::Skipped => (StatusState::Success, "Not built".into()),
    };
    let name = &output.attribute;
    // The page of the build has the reason for those without a log.
    let url = match output.has_derivation {
        true => format!("{page}/logs?output={}", percent_encode(name)),
        false => page.into(),
    };
    status(Some(name), state, &text, url)
}

/// An output that has a status, but that the build does not know now.
fn of_missing(name: &str, build: &BuildSummary, page: &str) -> CommitStatus {
    let (state, text) = match build.state {
        BuildState::Queued | BuildState::Evaluating | BuildState::Building => {
            (StatusState::Pending, "Building again")
        }
        BuildState::Succeeded => (StatusState::Success, "Not in the flake any more"),
        BuildState::Failed | BuildState::Cancelled | BuildState::NotAllowed => {
            (StatusState::Error, "Not built")
        }
    };
    status(Some(name), state, text, page.into())
}

fn status(output: Option<&str>, state: StatusState, text: &str, url: String) -> CommitStatus {
    let is_short = text.chars().count() <= MAX_DESCRIPTION;
    let description = match is_short {
        true => text.into(),
        false => text
            .chars()
            .take(MAX_DESCRIPTION - 1)
            .chain(['…'])
            .collect(),
    };
    CommitStatus {
        output: output.map(Into::into),
        state,
        description,
        url,
    }
}

#[cfg(test)]
#[path = "wording_test.rs"]
mod tests;
