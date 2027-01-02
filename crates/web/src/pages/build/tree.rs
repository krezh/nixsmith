use std::collections::BTreeSet;

use leptos::html;
use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, BuildState, WorkState};
use web_sys::Element;

use super::cached::cached;
use super::context::Context;
use super::evaluation::evaluation;
use super::outputs::{Kind, Named, look, outputs};
use super::section::section;
use super::shared::{shared, shared_look};
use super::warnings::warnings;
use super::wires::draw;
use crate::parts::each;
use crate::size::on_resize;

/// The lines from the evaluation to what had to be built of each kind, and to everything else.
pub fn tree(
    context: Context,
    details: Memo<BuildDetails>,
    find: RwSignal<String>,
) -> impl IntoView {
    let wanted = Memo::new(move |_| find.get().trim().to_lowercase());
    let all = Memo::new(move |_| outputs(&details.read(), &wanted.read()));
    let split = move |is_cached: bool| {
        let all = all.read();
        let wanted = all.iter().filter(|o| o.is_cached() == is_cached);
        wanted.cloned().collect::<Vec<Named>>()
    };
    let found = Memo::new(move |_| split(false));
    let in_cache = Memo::new(move |_| {
        let mut in_cache = split(true);
        in_cache.sort_by_key(|o| Kind::ALL.iter().position(|kind| *kind == o.kind));
        in_cache
    });
    let has_shared =
        Memo::new(move |_| details.read().shared.total > 0 && wanted.read().is_empty());
    let warned = Memo::new(move |_| match wanted.read().is_empty() {
        true => details.read().warnings.clone(),
        false => Vec::new(),
    });
    let has_warnings = Memo::new(move |_| !warned.read().is_empty());
    // What failed and is shown itself.
    let explained = Memo::new(move |_| {
        let found = found.read();
        let failed = found.iter().map(|output| &output.details);
        let failed = failed.filter(|output| output.state == WorkState::Failed);
        let paths = failed.filter_map(|output| output.derivation.clone());
        let mut explained: BTreeSet<String> = paths.collect();
        if has_shared.get() {
            let details = details.read();
            let shared = details
                .shared_derivations
                .iter()
                .map(|shared| &shared.details);
            let failed = shared.filter(|shared| shared.state == WorkState::Failed);
            explained.extend(failed.map(|shared| shared.derivation.clone()));
        }
        explained
    });
    let kinds = move || {
        let found = found.read();
        let is_there = |kind: &Kind| found.iter().any(|output| output.kind == *kind);
        Kind::ALL.into_iter().filter(is_there).collect::<Vec<_>>()
    };
    let sections = each(
        kinds,
        |kind| *kind,
        move |kind| {
            let kind = kind.get_untracked();
            let own = Memo::new(move |_| {
                let found = found.read();
                let own = found.iter().filter(|output| output.kind == kind);
                own.cloned().collect::<Vec<_>>()
            });
            section(context, kind, own, explained)
        },
    );
    let total = Memo::new(move |_| details.read().outputs.len());
    let has_outputs = Memo::new(move |_| total.get() > 0);
    let is_searching = Memo::new(move |_| !wanted.read().is_empty());
    let has_cached = Memo::new(move |_| !in_cache.read().is_empty());
    let nothing_matches = move || {
        (has_outputs.get() && all.read().is_empty())
            .then(|| view! { <li class="none soft">"No output has this name."</li> })
    };
    let search = move || {
        has_outputs.get().then(|| {
            view! {
                <div class="find">
                    <input
                        type="search"
                        placeholder="Find an output"
                        aria-label="Find an output"
                        prop:value=find
                        on:input:target=move |event| find.set(event.target().value())
                    />
                </div>
            }
        })
    };
    let list = NodeRef::<html::Ul>::new();
    let element = move || list.get().map(|list| -> Element { list.into() });
    on_resize(element, draw);
    // The colors can change while the size stays.
    let looks = Memo::new(move |_| {
        let found = found.read();
        let of = |kind| {
            found
                .iter()
                .filter(move |o| o.kind == kind)
                .cloned()
                .collect::<Vec<_>>()
        };
        let outputs = Kind::ALL.map(|kind| look(&of(kind)));
        let details = details.read();
        (
            outputs,
            has_cached.get(),
            details.build.state,
            shared_look(&details),
        )
    });
    Effect::new(move |_| {
        looks.track();
        request_animation_frame(move || {
            if let Some(Some(list)) = list.try_get_untracked() {
                draw(&list);
            }
        });
    });
    let is_live = Memo::new(move |_| {
        let state = details.read().build.state;
        matches!(state, BuildState::Evaluating | BuildState::Building)
    });
    view! {
        {search}
        <ul class="tree" class:live=is_live node_ref=list>
            {evaluation(context, details)}
            {move || has_warnings.get().then(|| warnings(warned))}
            {move || has_shared.get().then(|| shared(context, details))}
            {sections}
            {move || has_cached.get().then(|| cached(in_cache, total, is_searching))}
            {nothing_matches}
            <svg class="net" aria-hidden="true"></svg>
        </ul>
    }
}
