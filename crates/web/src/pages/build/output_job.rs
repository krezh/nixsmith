use leptos::prelude::*;
use nixsmith_core::views::WorkState;
use nixsmith_core::words::stopwatch;

use super::cell::system_name;
use super::job::Job;
use super::outputs::Named;
use super::texts::state_text;
use crate::clock::use_clock;

/// An output other than a NixOS system that is being built, or was.
pub fn output_job(output: Memo<Named>) -> Job {
    let first = output.get_untracked();
    let look = Memo::new(move |_| output.read().look());
    // What is being built for it now, which can be something that it needs.
    let log = Memo::new(move |previous: Option<&Option<String>>| {
        let details = &output.read().details;
        let steps = details.progress.steps.iter();
        let running = steps.filter(|step| step.state == WorkState::Building);
        let running: Vec<&String> = running.map(|step| &step.derivation).collect();
        let previous = previous.and_then(Option::as_ref);
        match output.read().is_running() {
            true => {
                let same = running.iter().find(|step| Some(**step) == previous);
                same.or(running.first()).copied().or(previous).cloned()
            }
            false => details.derivation.clone(),
        }
    });
    let clock = use_clock();
    let time = Memo::new(move |_| {
        let output = output.read();
        if let Some(since) = output.downloads_since() {
            let text = clock.text(move |now| format!("Downloading, {}", stopwatch(now - since)));
            return text.get();
        }
        match output.details.progress.period.started_at {
            Some(start) if output.is_running() => {
                clock.text(move |now| stopwatch(now - start)).get()
            }
            _ => state_text(&output.details),
        }
    });
    Job {
        key: first.details.attribute.clone(),
        name: first.name.clone(),
        title: view! { {first.name.clone()}{system_name(&first)} }.into_any(),
        look,
        time,
        log,
        output: Some(first.details.attribute),
    }
}
