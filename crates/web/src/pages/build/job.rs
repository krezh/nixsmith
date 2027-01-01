use gloo_timers::callback::Timeout;
use leptos::prelude::*;
use nixsmith_core::views::WorkState;
use nixsmith_core::words::stopwatch;

use super::cell::system_name;
use super::context::Context;
use super::outputs::Named;
use super::texts::state_text;
use crate::clock::use_clock;
use crate::parts::{LogBox, chevron, fold};

/// How long a finished output stays where it was, in milliseconds.
const LINGER: u32 = 1300;

/// An output other than a NixOS system that is being built, or was. `settle` is called when it has
/// been finished for a moment and nobody reads its log.
pub fn job(
    context: Context,
    output: Memo<Named>,
    settle: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let first = output.get_untracked();
    let attribute = first.details.attribute.clone();
    let is_running = Memo::new(move |_| output.read().is_running());
    let is_open = RwSignal::new(is_running.get_untracked());
    let is_read = RwSignal::new(false);
    // What is being built for it now, which can be something that it needs.
    let step = Memo::new(move |previous: Option<&Option<String>>| {
        let details = &output.read().details;
        let steps = details.progress.steps.iter();
        let running = steps.filter(|step| step.state == WorkState::Building);
        let running: Vec<&String> = running.map(|step| &step.derivation).collect();
        let previous = previous.and_then(Option::as_ref);
        match details.state {
            WorkState::Building => {
                let same = running.iter().find(|step| Some(**step) == previous);
                same.or(running.first()).copied().or(previous).cloned()
            }
            _ => details.derivation.clone(),
        }
    });
    let has_ended = RwSignal::new(false);
    Effect::new(move |was: Option<bool>| {
        let now = is_running.get();
        if let Some(was) = was.filter(|was| *was != now) {
            has_ended.set(was);
            if now {
                is_open.set(true);
            }
        }
        now
    });
    Effect::new(move |_| {
        if !has_ended.get() || is_read.get() {
            return;
        }
        let settle = settle.clone();
        let end = move || {
            let is_read = is_read.try_get_untracked().unwrap_or(true);
            if !is_read && has_ended.try_get_untracked() == Some(true) {
                has_ended.set(false);
                is_open.set(false);
                settle();
            }
        };
        Timeout::new(LINGER, end).forget();
    });
    let toggle = move |_| {
        if !is_open.get_untracked()
            && !is_running.get_untracked()
            && let Some(step) = step.get_untracked()
        {
            context.tails.read(context.build.get_untracked(), &step);
        }
        is_open.update(|is_open| *is_open = !*is_open);
    };
    let clock = use_clock();
    let time = Memo::new(move |_| {
        let details = &output.read().details;
        match details.progress.period.started_at {
            Some(start) if is_running.get() => clock.text(move |now| stopwatch(now - start)).get(),
            _ => state_text(details),
        }
    });
    let log = {
        let (name, attribute) = (first.name.clone(), attribute.clone());
        move || {
            let (name, attribute) = (name.clone(), attribute.clone());
            move || {
                let Some(step) = step.get() else {
                    return view! { <p class="lines">"Waiting for what it needs"</p> }.into_any();
                };
                is_read.set(false);
                let nothing = move || match is_running.get() {
                    true => "No output yet",
                    false => "It printed nothing",
                };
                view! {
                    <LogBox
                        tail=context.tails.of(&step)
                        name=name.clone()
                        href=context.log_page(Some(&attribute), Some(&step))
                        nothing=Signal::derive(nothing)
                        is_read=is_read
                    />
                }
                .into_any()
            }
        }
    };
    view! {
        <li
            class=move || format!("cell job {}", output.read().look().class())
            class:open=is_open
            data-moves=attribute
        >
            <button class="sh" aria-expanded=move || is_open.get().to_string() on:click=toggle>
                <b>{first.name.clone()}{system_name(&first)}</b>
                <span>{time}</span>
                {chevron()}
            </button>
            {fold(move || is_open.get(), log)}
        </li>
    }
}
