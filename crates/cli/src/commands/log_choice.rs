use nixsmith_core::StorePath;
use nixsmith_core::views::{BuildDetails, OutputDetails, WorkState};
use nixsmith_core::words::OutputName;

use crate::problem::Problem;

const EVALUATION: &str = "evaluation";

/// Which log is meant, as the API calls it. Without a choice, the one that says what failed.
pub fn choose_log(details: &BuildDetails, wanted: Option<&str>) -> Result<String, Problem> {
    let Some(wanted) = wanted else {
        return without_choice(details);
    };
    if wanted == EVALUATION {
        return Ok(wanted.into());
    }
    if wanted.ends_with(".drv")
        && let Ok(derivation) = wanted.parse::<StorePath>()
    {
        return Ok(derivation.to_string());
    }
    let outputs = &details.outputs;
    let mut found: Vec<&OutputDetails> = outputs
        .iter()
        .filter(|output| output.attribute == wanted)
        .collect();
    if found.is_empty() {
        found = outputs
            .iter()
            .filter(|output| OutputName::read(&output.attribute).name == wanted)
            .collect();
    }
    match found.as_slice() {
        [output] => log_of(output).ok_or_else(|| {
            let problem = format!("{wanted} has no log, because it could not be evaluated");
            Problem::Choice(problem)
        }),
        [] => Err(Problem::Choice(format!(
            "this build has no output called {wanted}. It has: {}",
            names(outputs.iter())
        ))),
        several => Err(Problem::Choice(format!(
            "several outputs are called {wanted}: {}",
            names(several.iter().copied())
        ))),
    }
}

fn without_choice(details: &BuildDetails) -> Result<String, Problem> {
    let outputs = &details.outputs;
    let has_failed = |output: &&OutputDetails| {
        matches!(
            output.state,
            WorkState::Failed | WorkState::DependencyFailed
        )
    };
    let failed = outputs.iter().filter(has_failed);
    if let Some(log) = failed.clone().find_map(log_of) {
        return Ok(log);
    }
    // Reading the flake is all that happened, or what went wrong.
    if outputs.is_empty() || failed.count() > 0 {
        return Ok(EVALUATION.into());
    }
    Err(Problem::Choice(format!(
        "which log? evaluation, or one of: {}",
        names(outputs.iter())
    )))
}

/// What an output needs can have failed before it.
fn log_of(output: &OutputDetails) -> Option<String> {
    let failed = output.failed_derivation.as_ref();
    failed.or(output.derivation.as_ref()).cloned()
}

fn names<'a>(outputs: impl Iterator<Item = &'a OutputDetails>) -> String {
    let names: Vec<&str> = outputs.map(|output| output.attribute.as_str()).collect();
    names.join(", ")
}

#[cfg(test)]
#[path = "log_choice_test.rs"]
mod tests;
