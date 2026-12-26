use leptos::prelude::*;
use nixsmith_core::views::{OutputDetails, WorkState};
use nixsmith_core::words::sentence;

use super::branch::branch;
use super::facts::facts;
use super::track::{Named, Shown};
use crate::api::escape;
use crate::parts::state;
use crate::shown_state::{Look, Shown as _};

/// An output that is not built, or not yet. The build has an id and the time when it started.
pub fn output_row(
    (build, started_at): (i64, i64),
    output: Named,
    shown: Shown,
    is_last: bool,
) -> impl IntoView {
    let Named { details, name } = output;
    let (look, state_name) = details.state.shown();
    let is_open = shown.is_open(&details);
    let progress = &details.progress;
    let bar = (look == Look::Running && progress.total > 0).then(|| {
        let percent = progress.succeeded * 100 / progress.total;
        view! { <span class="prog"><i style=format!("width:{percent}%")></i></span> }
    });
    let kind = [Some(name.kind.to_owned()), name.system];
    let kind: Vec<String> = kind.into_iter().flatten().collect();
    let message = message(&details);
    let content = is_open.then(|| {
        let ends = shown.log_ends;
        let failure = (look == Look::Bad).then(|| ends.failure(build, started_at, &details));
        view! { <div class="det">{facts(&details)}{failure}{log(build, &details)}</div> }
    });
    let toggle = move |_| shown.toggle(&details);
    view! {
        <li class:last=is_last>
            <i class="trunk"></i>
            {branch(look)}
            <button class="out" aria-expanded=is_open.to_string() on:click=toggle>
                <span class="t">{name.name}" "<span class="soft">{kind.join(", ")}</span></span>
                {state(look, state_name)}
                <span class="m">{message}</span>
                {bar}
            </button>
            {content}
        </li>
    }
}

fn message(output: &OutputDetails) -> String {
    let progress = &output.progress;
    let reason = output.reason.as_deref().map(str::trim);
    // Nix puts the actual problem at the end.
    let reason = reason.and_then(|reason| reason.lines().last());
    let reason = reason.map(|line| sentence(line.trim()));
    match output.state {
        WorkState::Building => {
            let built = format!("{} of {} built", progress.succeeded, progress.total);
            match progress.building.as_slice() {
                [] => built,
                [name] => format!("{built}, now {name}"),
                [name, more @ ..] => format!("{built}, now {name} and {} more", more.len()),
            }
        }
        WorkState::Waiting if progress.succeeded > 0 => format!(
            "{} of {} built, waiting for a free pod",
            progress.succeeded, progress.total
        ),
        WorkState::Waiting => "Waiting for what it needs, or for a free pod".into(),
        WorkState::DependencyFailed => match output.failed_derivation.as_deref() {
            Some(path) => format!("It needs {}, which failed", name_of(path)),
            None => reason.unwrap_or_else(|| "Something that it needs failed".into()),
        },
        WorkState::Failed => reason.unwrap_or_else(|| "The build of it failed".into()),
        WorkState::Cancelled => reason.unwrap_or_else(|| "The build was cancelled".into()),
        WorkState::Skipped => reason.unwrap_or_else(|| "No pod can build it".into()),
        WorkState::Succeeded => String::new(),
    }
}

/// `hello-2.12` for `<hash>-hello-2.12.drv`.
fn name_of(path: &str) -> &str {
    let name = path.split_once('-').map_or(path, |(_, name)| name);
    name.strip_suffix(".drv").unwrap_or(name)
}

fn log(build: i64, output: &OutputDetails) -> Option<impl IntoView + use<>> {
    let text = match output.state.shown().0 {
        Look::Running => "Follow the log",
        Look::Bad if output.failed_derivation.is_some() => "Read the whole log",
        _ => return None,
    };
    let attribute = escape(&output.attribute);
    let failed = output.failed_derivation.as_deref().map(escape);
    let failed = failed.map(|failed| format!("&derivation={failed}"));
    let failed = failed.unwrap_or_default();
    let href = format!("/builds/{build}/logs?output={attribute}{failed}");
    Some(view! { <a class="btn line" href=href>{text}</a> })
}
