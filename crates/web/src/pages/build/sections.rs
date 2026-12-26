use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, BuildState, Period, Progress};
use nixsmith_core::words::{count, duration, number, outcome};

use super::branch::stop;
use crate::clock::use_clock;
use crate::parts::state;
use crate::shown_state::Look;

/// The first stop: reading the flake.
pub fn evaluation(details: &BuildDetails, is_last: bool) -> impl IntoView + use<> {
    let build = &details.build;
    let log = format!("/builds/{}/evaluation", build.id);
    let period = details.evaluation.unwrap_or_default();
    let has_outputs = !details.outputs.is_empty();
    let (look, content) = match build.state {
        BuildState::Queued => (
            Look::Waiting,
            view! { <b>"Waiting for a free pod"</b><p class="soft">"Then the flake is read."</p> }
                .into_any(),
        ),
        BuildState::Evaluating => (
            Look::Running,
            view! {
                <b>{since("Reading the flake", period)}</b>
                <p class="soft"><a href=log>"Follow the log"</a></p>
            }
            .into_any(),
        ),
        BuildState::Failed if !has_outputs => (Look::Bad, failure(build.reason.clone(), log)),
        BuildState::Cancelled | BuildState::NotAllowed if !has_outputs => (
            Look::Off,
            view! { <b>"Nothing was built"</b><p class="soft">{outcome(build)}</p> }.into_any(),
        ),
        _ if !has_outputs => (
            Look::Done,
            view! {
                <b>{took("Evaluated", period)}</b>
                <p class="soft">
                    "The flake has no packages, checks, NixOS systems or dev shells to build."
                </p>
                <p><a href=log>"Read the evaluation log"</a></p>
            }
            .into_any(),
        ),
        _ => {
            let outputs = count(details.outputs.len() as u64, "output");
            // Otherwise the next stop says it.
            let cached = details
                .derivations_in_caches
                .filter(|_| details.shared.total == 0);
            let cached = cached
                .filter(|cached| *cached > 0)
                .map(|cached| format!(" {} came from caches.", count(cached, "derivation")));
            (
                Look::Done,
                view! {
                    <b>{took("Evaluated", period)}</b>
                    <p class="soft">{outputs}"."{cached}" "<a href=log>"Read the log"</a></p>
                }
                .into_any(),
            )
        }
    };
    section(look, content, is_last)
}

fn failure(reason: Option<String>, log: String) -> AnyView {
    let reason = reason.map(|reason| view! { <pre>{reason}</pre> });
    view! {
        {state(Look::Bad, "The flake could not be evaluated")}
        <p class="soft before">"Nothing was built."</p>
        {reason}
        <a class="btn line" href=log>"Read the evaluation log"</a>
    }
    .into_any()
}

/// The second stop: what several outputs need.
pub fn shared(details: &BuildDetails, is_last: bool) -> Option<impl IntoView + use<>> {
    let shared = &details.shared;
    if shared.total == 0 {
        return None;
    }
    let is_over = shared.period.finished_at.is_some();
    let look = match shared {
        Progress { failed: 1.., .. } => Look::Bad,
        Progress { building, .. } if !building.is_empty() => Look::Running,
        _ if shared.succeeded == shared.total => Look::Done,
        _ if is_over || details.build.finished_at.is_some() => Look::Off,
        _ => Look::Waiting,
    };
    let title = match look {
        Look::Done => took("Shared dependencies built", shared.period).into_any(),
        Look::Running => since("Building shared dependencies", shared.period).into_any(),
        Look::Bad if shared.failed == 1 => "1 shared dependency failed".into_any(),
        Look::Bad => format!("{} shared dependencies failed", number(shared.failed)).into_any(),
        Look::Waiting => "Shared dependencies wait for a free pod".into_any(),
        Look::Off => "Shared dependencies were not built".into_any(),
    };
    let progress = (look != Look::Done).then(|| {
        let built = format!(
            "{} of {} built",
            number(shared.succeeded),
            number(shared.total)
        );
        match shared.building.first() {
            Some(name) => format!("{built}, now {name}. "),
            None => format!("{built}. "),
        }
    });
    let cached = details.derivations_in_caches.filter(|cached| *cached > 0);
    let cached = cached.map(|cached| format!(" {} more came from caches.", number(cached)));
    let what = count(shared.total, "derivation");
    let log = matches!(look, Look::Running | Look::Bad).then(|| {
        let href = format!("/builds/{}/logs", details.build.id);
        let text = if look == Look::Bad {
            "Read the logs"
        } else {
            "Follow the logs"
        };
        view! { " "<a href=href>{text}</a> }
    });
    let content = view! {
        <b>{title}</b>
        <p class="soft">
            {progress}{what}" that several outputs need, once for all of them."{cached}{log}
        </p>
    };
    Some(section(look, content.into_any(), is_last))
}

fn section(look: Look, content: AnyView, is_last: bool) -> impl IntoView {
    view! {
        <li class="sec" class:last=is_last>
            <i class="trunk"></i>
            {stop(look)}
            {content}
        </li>
    }
}

/// Such as `Evaluated in 38 s`.
fn took(what: &str, period: Period) -> String {
    match (period.started_at, period.finished_at) {
        (Some(start), Some(end)) => format!("{what} in {}", duration(end - start)),
        _ => what.into(),
    }
}

/// Such as `Reading the flake for 20 s`.
fn since(what: &'static str, period: Period) -> impl IntoView {
    use_clock().text(move |now| match period.started_at {
        Some(start) => format!("{what} for {}", duration(now - start)),
        None => what.into(),
    })
}
