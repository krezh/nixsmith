use std::collections::{BTreeSet, HashMap};

use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, OutputDetails, WorkState};
use nixsmith_core::words::OutputName;

use super::built::built;
use super::failure::LogEnds;
use super::output::output_row;
use super::sections::{evaluation, shared};
use crate::parts::each;
use crate::shown_state::{Look, Shown as _};

/// What the user has opened and searched for. It stays when the build changes.
#[derive(Clone, Copy)]
pub struct Shown {
    find: RwSignal<String>,
    open: RwSignal<HashMap<String, bool>>,
    /// The output that was being built first when the page was opened.
    first_running: RwSignal<Option<String>>,
    pub log_ends: LogEnds,
}

impl Shown {
    pub fn new() -> Self {
        Self {
            find: RwSignal::new(String::new()),
            open: RwSignal::new(HashMap::new()),
            first_running: RwSignal::new(None),
            log_ends: LogEnds::new(),
        }
    }

    /// For another build.
    pub fn forget(self) {
        self.open.set(HashMap::new());
        self.first_running.set(None);
        self.log_ends.forget();
    }

    fn note_first(self, details: &BuildDetails) {
        if self.first_running.read_untracked().is_none() {
            let mut outputs = details.outputs.iter();
            let first = outputs.find(|output| output.state == WorkState::Building);
            if let Some(first) = first {
                self.first_running.set(Some(first.attribute.clone()));
            }
        }
    }

    /// Failures are open from the start, and so is the first output that is being built.
    pub fn is_open(self, output: &OutputDetails) -> bool {
        let chosen = self.open.read().get(&output.attribute).copied();
        chosen.unwrap_or_else(|| {
            output.state.shown().0 == Look::Bad
                || self.first_running.read().as_ref() == Some(&output.attribute)
        })
    }

    pub fn toggle(self, output: &OutputDetails) {
        let is_open = untrack(|| self.is_open(output));
        self.open.update(|open| {
            open.insert(output.attribute.clone(), !is_open);
        });
    }
}

/// An output with its name in parts.
#[derive(Clone, PartialEq)]
pub struct Named {
    pub details: OutputDetails,
    pub name: OutputName,
}

/// The line from the evaluation to each output.
pub fn track(details: Memo<BuildDetails>, shown: Shown) -> impl IntoView {
    shown.note_first(&details.read_untracked());
    Effect::new(move |_| shown.note_first(&details.read()));
    let id = Memo::new(move |_| details.with(|details| details.build.id));
    let started_at = Memo::new(move |_| details.with(|details| details.build.started_at));
    let find = Memo::new(move |_| shown.find.get().trim().to_lowercase());
    let split = Memo::new(move |_| split(&details.read().outputs, &find.read()));
    let finished = Memo::new(move |_| split.with(|(_, finished)| finished.clone()));
    let is_empty =
        Memo::new(move |_| split.with(|(rest, finished)| rest.is_empty() && finished.is_empty()));
    // Where the line ends, if nothing is built yet.
    let last = Memo::new(move |_| {
        split.with(|(rest, finished)| {
            let last = rest.last().filter(|_| finished.is_empty())?;
            Some(last.details.attribute.clone())
        })
    });

    let has_outputs = Memo::new(move |_| details.with(|details| !details.outputs.is_empty()));
    let search = move || {
        has_outputs.get().then(|| {
            view! {
                <div class="filt">
                    <input
                        type="search"
                        placeholder="Find an output"
                        aria-label="Find an output"
                        prop:value=shown.find
                        on:input:target=move |event| shown.find.set(event.target().value())
                    />
                </div>
            }
        })
    };
    let is_searching = Memo::new(move |_| !find.read().is_empty());
    let sections = move || {
        (!is_searching.get()).then(|| {
            view! {
                {move || evaluation(&details.read(), is_empty.get())}
                {move || shared(&details.read(), is_empty.get())}
            }
        })
    };
    let rows = each(
        move || split.with(|(rest, _)| rest.clone()),
        |named| named.details.attribute.clone(),
        move |named| {
            move || {
                let named = named.get();
                let is_last = last.read().as_ref() == Some(&named.details.attribute);
                output_row((id.get(), started_at.get()), named, shown, is_last)
            }
        },
    );
    let nothing_matches = move || {
        let nothing = view! { <li class="none soft">"No output matches."</li> };
        (is_searching.get() && is_empty.get()).then_some(nothing)
    };
    view! {
        {search}
        <ul class="track">{sections}{rows}{built(id, finished)}{nothing_matches}</ul>
    }
}

/// Those that are not built, or not yet, and those that are.
fn split(outputs: &[OutputDetails], find: &str) -> (Vec<Named>, Vec<Named>) {
    let is_wanted =
        |named: &Named| find.is_empty() || named.details.attribute.to_lowercase().contains(find);
    let (mut finished, mut rest): (Vec<Named>, Vec<Named>) = named(outputs)
        .into_iter()
        .filter(is_wanted)
        .partition(|named| named.details.state == WorkState::Succeeded);
    rest.sort_by_key(|named| match named.details.state.shown().0 {
        Look::Bad => 0,
        Look::Running => 1,
        Look::Waiting => 2,
        Look::Done | Look::Off => 3,
    });
    // Those that took longest first.
    finished.sort_by_key(|named| (named.details.was_in_cache, -length(&named.details)));
    (rest, finished)
}

fn length(output: &OutputDetails) -> i64 {
    let period = output.progress.period;
    period.finished_at.unwrap_or(0) - period.started_at.unwrap_or(0)
}

/// The system is only shown if there are several.
fn named(outputs: &[OutputDetails]) -> Vec<Named> {
    let names: Vec<OutputName> = outputs
        .iter()
        .map(|output| OutputName::read(&output.attribute))
        .collect();
    let systems: BTreeSet<&str> = names.iter().filter_map(|n| n.system.as_deref()).collect();
    let has_several = systems.len() > 1;
    let all = outputs.iter().zip(names.iter());
    all.map(|(output, name)| Named {
        details: output.clone(),
        name: OutputName {
            system: name.system.clone().filter(|_| has_several),
            ..name.clone()
        },
    })
    .collect()
}
