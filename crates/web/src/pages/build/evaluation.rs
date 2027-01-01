use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, BuildState, Period};
use nixsmith_core::words::{duration, number, outcome, stopwatch};

use super::context::Context;
use crate::clock::use_clock;
use crate::parts::{LogBox, chevron, fold};
use crate::shown_state::Look;

/// The name of its log.
const LOG: &str = "evaluation";

#[derive(Clone, PartialEq)]
struct Stop {
    look: Look,
    title: &'static str,
    /// Goes after how long it took.
    text: String,
    period: Period,
    reason: Option<String>,
}

/// The first stop, where the flake is evaluated.
pub fn evaluation(context: Context, details: Memo<BuildDetails>) -> impl IntoView {
    let stop = Memo::new(move |_| details.with(stop));
    let look = Memo::new(move |_| stop.read().look);
    let is_running = Memo::new(move |_| look.get() == Look::Running);
    let is_open = RwSignal::new(is_running.get_untracked());
    let is_read = RwSignal::new(false);
    Effect::new(move |was: Option<bool>| {
        let now = is_running.get();
        if was.is_some_and(|was| was != now) && !is_read.get_untracked() {
            is_open.set(now);
        }
        now
    });
    let has_log = move || !matches!(look.get(), Look::Waiting | Look::Off);
    let toggle = move |_| {
        if !is_open.get_untracked() && !is_running.get_untracked() {
            context.tails.read(context.build.get_untracked(), LOG);
        }
        is_open.update(|is_open| *is_open = !*is_open);
    };
    let clock = use_clock();
    let text = Memo::new(move |_| {
        let stop = stop.get();
        let time = match (stop.period.started_at, stop.period.finished_at) {
            (Some(start), None) if stop.look == Look::Running => {
                clock.text(move |now| stopwatch(now - start)).get()
            }
            (Some(start), Some(end)) => duration(end - start),
            _ => String::new(),
        };
        let text = stop.text;
        match (time.is_empty(), text.is_empty()) {
            (true, _) => text,
            (_, true) => time,
            // A sentence of its own.
            _ if text.starts_with(char::is_uppercase) => format!("{time}. {text}"),
            _ => format!("{time}, {text}"),
        }
    });
    let log = move || {
        let href = format!("/builds/{}/evaluation", context.build.get());
        let nothing = move || match is_running.get() {
            true => "No output yet",
            false => "It printed nothing",
        };
        let tail = context.tails.of(LOG);
        view! {
            <LogBox
                tail=tail
                name="the evaluation"
                href=href
                nothing=Signal::derive(nothing)
                is_read=is_read
            />
        }
    };
    let head = move || match has_log() {
        true => view! {
            <button class="sh" aria-expanded=move || is_open.get().to_string() on:click=toggle>
                <b>{move || stop.read().title}</b>
                {chevron()}
            </button>
        }
        .into_any(),
        false => view! { <b>{move || stop.read().title}</b> }.into_any(),
    };
    let reason = move || {
        let reason = stop.read().reason.clone()?;
        Some(view! { <div class="plate"><div class="why"><pre>{reason}</pre></div></div> })
    };
    view! {
        <li data-look=move || look.get().class()>
            <i class="stop"></i>
            <div class="start" class:open=is_open>
                {head}
                <div class="soft">{text}</div>
                {fold(move || is_open.get(), log)}
            </div>
            {reason}
        </li>
    }
}

fn stop(details: &BuildDetails) -> Stop {
    let build = &details.build;
    let has_outputs = !details.outputs.is_empty();
    let mut reason = None;
    let (look, title, text) = match build.state {
        BuildState::Queued => {
            let text = "Then the flake is evaluated".to_owned();
            (Look::Waiting, "Waiting for a free pod", text)
        }
        BuildState::Evaluating => (Look::Running, "Evaluating the flake", String::new()),
        BuildState::Failed if !has_outputs => {
            reason.clone_from(&build.reason);
            let title = "The flake could not be evaluated";
            (Look::Bad, title, "Nothing was built".to_owned())
        }
        BuildState::Cancelled | BuildState::NotAllowed if !has_outputs => {
            (Look::Off, "Nothing was built", outcome(build))
        }
        _ if !has_outputs => {
            let text = "The flake has no packages, checks, NixOS systems or dev shells to build";
            (Look::Done, "Flake evaluated", text.to_owned())
        }
        _ => {
            let cached = details.derivations_in_caches.filter(|cached| *cached > 0);
            let cached = cached.map(|cached| match cached {
                1 => "1 derivation came from caches".to_owned(),
                _ => format!("{} derivations came from caches", number(cached)),
            });
            (Look::Done, "Flake evaluated", cached.unwrap_or_default())
        }
    };
    Stop {
        look,
        title,
        text,
        period: details.evaluation.unwrap_or_default(),
        reason,
    }
}
