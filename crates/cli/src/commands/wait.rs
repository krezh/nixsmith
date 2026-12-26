use nixsmith_core::views::{BuildDetails, BuildSummary};
use nixsmith_core::words;

use crate::access::Access;
use crate::endpoint::endpoint;
use crate::events::Events;
use crate::output::say;
use crate::problem::Problem;

/// Follows a build until it has ended, and says how far it is.
pub async fn wait_for(access: &Access, build: i64) -> Result<BuildDetails, Problem> {
    let address = endpoint(&["builds", &build.to_string(), "events"], &[]);
    let mut events = Events::new(access.api()?, address);
    let mut said = String::new();
    loop {
        let event = events.next().await;
        let event = event.map_err(Problem::about(format!("Build {build}")))?;
        if event.name != "page" {
            continue;
        }
        let details: BuildDetails =
            serde_json::from_str(&event.data).map_err(|error| Problem::Server(error.into()))?;
        let progress = progress(&details.build);
        if progress != said {
            say(&progress);
            said = progress;
        }
        if details.build.finished_at.is_some() {
            return Ok(details);
        }
    }
}

fn progress(build: &BuildSummary) -> String {
    let state = words::build_state(build.state);
    match words::outcome(build) {
        outcome if outcome.is_empty() => state.into(),
        outcome => format!("{state}: {outcome}"),
    }
}
