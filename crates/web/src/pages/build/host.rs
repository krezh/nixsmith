use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use nixsmith_core::views::WorkState;
use nixsmith_core::words::stopwatch;

use super::context::Context;
use super::outputs::Named;
use super::pod::{place, troubles};
use super::steps::steps;
use super::texts::version_text;
use crate::clock::use_clock;

/// A NixOS system that is being built.
pub fn host(
    context: Context,
    output: Memo<Named>,
    is_open: Memo<bool>,
    flip: impl Fn() + Clone + Send + 'static,
) -> impl IntoView {
    let Named { name, details, .. } = output.get_untracked();
    let attribute = details.attribute;
    let progress = Memo::new(move |_| output.read().details.progress.clone());
    let built = move || {
        let progress = progress.read();
        format!("{} of {} built", progress.succeeded, progress.total)
    };
    let percent = Memo::new(move |_| {
        let progress = progress.read();
        progress.succeeded * 100 / progress.total.max(1)
    });
    // The newest line of the first step that has one.
    let newest = Memo::new(move |_| {
        let progress = progress.read();
        let running = progress.steps.iter();
        let mut running = running.filter(|step| step.state == WorkState::Building);
        let first = running.clone().next().map(|step| step.name.clone());
        let line = running.find_map(|step| {
            let tail = context.tails.of(&step.derivation);
            let line = tail.with(|tail| tail.lines.back().cloned())?;
            Some(format!("{}: {line}", step.name))
        });
        line.or(first)
            .unwrap_or_else(|| "Downloading what it needs".into())
    });
    let downloads_since = Memo::new(move |_| output.read().downloads_since());
    let clock = use_clock();
    let time = move || {
        let since = downloads_since.get()?;
        let text = clock.text(move |now| format!(", {}", stopwatch(now - since)));
        Some(text.get())
    };
    let on_key = {
        let flip = flip.clone();
        move |event: KeyboardEvent| {
            if matches!(event.key().as_str(), "Enter" | " ") {
                event.prevent_default();
                flip();
            }
        }
    };
    let on_click = {
        let flip = flip.clone();
        move |_| flip()
    };
    let strip = move || {
        let flip = flip.clone();
        // An open one shows its steps instead, once there is one.
        (!is_open.get() || downloads_since.get().is_some())
            .then(|| view! { <div class="term" on:click=move |_| flip()>{newest}{time}</div> })
    };
    let open_steps = {
        let attribute = attribute.clone();
        move || {
            is_open
                .get()
                .then(|| steps(context, attribute.clone(), progress))
        }
    };
    view! {
        <li class="cell run host" class:open=is_open data-moves=attribute>
            <div
                class="me"
                role="button"
                tabindex="0"
                aria-expanded=move || is_open.get().to_string()
                on:click=on_click
                on:keydown=on_key
            >
                <div class="top">
                    <div>
                        <b>{name}</b>
                        <span>{move || version_text(&output.read())}</span>
                    </div>
                    <span class="pc">{percent}"%"</span>
                </div>
                <div class="way" style=move || format!("--p:{}%", percent.get())><i></i></div>
                <p class="row"><span>{built}</span><span>{move || place(&progress.read())}</span></p>
                {move || troubles(&progress.read()).map(|text| view! { <p>{text}</p> })}
            </div>
            {strip}
            {open_steps}
        </li>
    }
}
