use std::collections::BTreeSet;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::views::{DerivationDetails, Period, Progress, WorkState};
use nixsmith_core::words::stopwatch;

use super::context::Context;
use super::texts::took;
use crate::api::{self, escape};
use crate::clock::use_clock;
use crate::parts::{LogBox, chevron, each, fold};
use crate::shown_state::{Look, Shown as _};

/// How many finished steps are shown above the running ones.
const LAST: usize = 3;
/// More earlier steps than this are only on the page with the logs.
const MOST_EARLIER: u64 = 200;
/// How long the log of a finished step stays open, in milliseconds.
const LINGER: u32 = 900;

/// The steps of an output, or those that several outputs share.
pub fn steps(context: Context, output: Option<String>, progress: Memo<Progress>) -> impl IntoView {
    // Those that someone has opened or closed do not go away.
    let touched = RwSignal::new(BTreeSet::<String>::new());
    let earlier = RwSignal::new(None::<Vec<DerivationDetails>>);
    let shown = Memo::new(move |previous: Option<&Vec<DerivationDetails>>| {
        let previous = previous.map(Vec::as_slice).unwrap_or_default();
        list(
            &progress.read().steps,
            previous,
            &earlier.read(),
            &touched.read(),
        )
    });
    let rows = each(move || shown.get(), |step| step.derivation.clone(), {
        let output = output.clone();
        move |step| row(context, output.clone(), step, touched)
    });
    let missing = Memo::new(move |_| {
        let shown = shown.read();
        let shown = shown
            .iter()
            .filter(|step| step.state == WorkState::Succeeded);
        progress
            .read()
            .succeeded
            .saturating_sub(shown.count() as u64)
    });
    let more = move || {
        let count = missing.get();
        let text = match count {
            0 => return None,
            1 => "1 earlier step".to_owned(),
            _ => format!("{count} earlier steps"),
        };
        let Some(output) = output.clone().filter(|_| count <= MOST_EARLIER) else {
            let href = context.log_page(output.as_deref(), None);
            return Some(view! { <a class="old" href=href>{text}</a> }.into_any());
        };
        let load = move |_| {
            let build = context.build.get_untracked();
            let path = format!("builds/{build}/derivations?output={}", escape(&output));
            spawn_local(async move {
                if let Ok(found) = api::read(&path).await {
                    earlier.try_set(Some(found));
                }
            });
        };
        Some(view! { <button class="old" on:click=load>{text}</button> }.into_any())
    };
    view! {
        <div class="steps">
            {more}
            <ul>{rows}</ul>
        </div>
    }
}

/// The finished ones and then the running ones, each in the order of time.
fn list(
    now: &[DerivationDetails],
    previous: &[DerivationDetails],
    earlier: &Option<Vec<DerivationDetails>>,
    touched: &BTreeSet<String>,
) -> Vec<DerivationDetails> {
    let is_running = |step: &&DerivationDetails| step.state == WorkState::Building;
    let finished: Vec<&DerivationDetails> = now.iter().filter(|s| !is_running(s)).collect();
    let keep = |step: &&DerivationDetails| {
        earlier.is_some() || step.state == WorkState::Failed || touched.contains(&step.derivation)
    };
    let (rest, last) = finished.split_at(finished.len().saturating_sub(LAST));
    let mut shown: Vec<DerivationDetails> = last.iter().copied().cloned().collect();
    shown.extend(rest.iter().copied().filter(keep).cloned());
    // Those that the server does not send any more.
    let old = earlier.iter().flatten();
    let old = old.filter(|step| matches!(step.state, WorkState::Succeeded | WorkState::Failed));
    for step in previous.iter().filter(keep).chain(old) {
        let is_same = |other: &DerivationDetails| other.derivation == step.derivation;
        if !now.iter().any(is_same) && !shown.iter().any(is_same) {
            let mut step = step.clone();
            if step.state == WorkState::Building {
                step.state = WorkState::Succeeded;
            }
            shown.push(step);
        }
    }
    shown.sort_by_key(|step| step.finished_at);
    shown.extend(now.iter().filter(is_running).cloned());
    shown
}

fn row(
    context: Context,
    output: Option<String>,
    step: Memo<DerivationDetails>,
    touched: RwSignal<BTreeSet<String>>,
) -> impl IntoView {
    let DerivationDetails {
        derivation, name, ..
    } = step.get_untracked();
    let look = Memo::new(move |_| step.read().state.shown().0);
    let first = look.get_untracked();
    let is_open = RwSignal::new(matches!(first, Look::Running | Look::Bad));
    let is_read = RwSignal::new(false);
    let read = {
        let derivation = derivation.clone();
        move || {
            context
                .tails
                .read(context.build.get_untracked(), &derivation)
        }
    };
    if first == Look::Bad {
        read();
    }
    Effect::new(move |was: Option<Look>| {
        let now = look.get();
        match (was, now) {
            (Some(Look::Running), Look::Done) => {
                let close = move || {
                    if is_read.try_get_untracked() == Some(false) {
                        is_open.try_set(false);
                    }
                };
                Timeout::new(LINGER, close).forget();
            }
            (Some(was), Look::Running) if was != now => is_open.set(true),
            _ => {}
        }
        now
    });
    let toggle = {
        let derivation = derivation.clone();
        move |_| {
            touched.try_update(|touched| touched.insert(derivation.clone()));
            if !is_open.get_untracked() && look.get_untracked() != Look::Running {
                read();
            }
            is_open.update(|is_open| *is_open = !*is_open);
        }
    };
    let clock = use_clock();
    let time = Memo::new(move |_| {
        let step = step.read();
        let (started_at, finished_at) = (step.started_at, step.finished_at);
        let period = Period {
            started_at,
            finished_at,
        };
        match (look.get(), started_at) {
            (Look::Running, Some(start)) => clock.text(move |now| stopwatch(now - start)).get(),
            (Look::Running, None) => String::new(),
            (Look::Bad, _) => took("Failed", period),
            _ => took("Built", period),
        }
    });
    let log = {
        let (derivation, name) = (derivation.clone(), name.clone());
        move || {
            let nothing = move || match look.get() {
                Look::Running => "No output yet",
                _ => "It printed nothing",
            };
            view! {
                <LogBox
                    tail=context.tails.of(&derivation)
                    name=name.clone()
                    href=context.log_page(output.as_deref(), Some(&derivation))
                    nothing=Signal::derive(nothing)
                    is_read=is_read
                />
            }
        }
    };
    view! {
        <li class=move || look.get().class() class:open=is_open>
            <i></i>
            <button class="sh" aria-expanded=move || is_open.get().to_string() on:click=toggle>
                <b>{name}</b>
                <span>{time}</span>
                {chevron()}
            </button>
            {fold(move || is_open.get(), log)}
        </li>
    }
}
