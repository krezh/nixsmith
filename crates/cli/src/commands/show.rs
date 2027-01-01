use nixsmith_core::views::{BuildDetails, BuildState, OutputDetails, WorkState};
use nixsmith_core::words::{self, OutputName};

use super::wait::wait_for;
use crate::access::Access;
use crate::endpoint::endpoint;
use crate::output::{now, print, print_json, result, safe_text};
use crate::problem::Problem;
use crate::table::table;

/// Returns false if the build was waited for and did not succeed.
pub async fn show(access: &Access, build: i64, wait: bool, json: bool) -> Result<bool, Problem> {
    let details = match wait {
        true => wait_for(access, build).await?,
        false => read(access, build).await?,
    };
    let printed = match json {
        true => print_json(&details),
        false => print(&describe(&details, &access.server, now())),
    };
    result(
        printed,
        !wait || details.build.state == BuildState::Succeeded,
    )
}

pub async fn read(access: &Access, build: i64) -> Result<BuildDetails, Problem> {
    let address = endpoint(&["builds", &build.to_string()], &[]);
    let details = access.api()?.get(&address).await;
    details.map_err(Problem::about(format!("Build {build}")))
}

pub fn describe(details: &BuildDetails, server: &str, now: i64) -> String {
    let build = &details.build;
    let mut text = safe_text(&format!(
        "{}\n{} {}{}. {}\n{server}/builds/{}\n",
        words::title(build),
        build.repo,
        words::short_commit(build),
        words::origin(build),
        words::summary(build, now),
        build.id
    ));
    if details.outputs.is_empty() {
        if let Some(reason) = &build.reason {
            text.push_str(&format!("\n{}\n", safe_text(reason.trim())));
        } else if build.state == BuildState::Succeeded {
            text.push_str("\nThe flake has nothing to build.\n");
        }
        return text;
    }
    let mut outputs: Vec<&OutputDetails> = details.outputs.iter().collect();
    // What needs attention is at the end, where a terminal shows it.
    outputs.sort_by_key(|output| match output.state {
        WorkState::Succeeded => 0,
        WorkState::Skipped | WorkState::Cancelled => 1,
        WorkState::Waiting => 2,
        WorkState::Building => 3,
        WorkState::Failed | WorkState::DependencyFailed => 4,
    });
    let rows: Vec<_> = outputs.into_iter().map(row).collect();
    text + "\n" + &table(&rows)
}

fn row(output: &OutputDetails) -> [String; 4] {
    let OutputName { name, kind, .. } = OutputName::read(&output.attribute);
    let progress = &output.progress;
    let reason = output.reason.as_deref().unwrap_or_default();
    let about = match output.state {
        WorkState::Succeeded if output.was_in_cache => "from the cache".into(),
        WorkState::Building => {
            let built = format!("{} of {} built", progress.succeeded, progress.total);
            match progress.building.first() {
                Some(now) => format!("{built}, now {now}"),
                None => built,
            }
        }
        WorkState::Succeeded | WorkState::Waiting => String::new(),
        _ => words::sentence(reason.lines().next().unwrap_or_default()),
    };
    let state = words::work_state(output.state).into();
    [state, name, kind.into(), about]
}

#[cfg(test)]
#[path = "show_test.rs"]
mod tests;
