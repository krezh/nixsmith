use leptos::html;
use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, BuildState};
use web_sys::Element;

use super::context::Context;
use super::evaluation::evaluation;
use super::outputs::{Kind, look, outputs};
use super::section::section;
use super::shared::shared;
use super::wires::draw;
use crate::parts::each;
use crate::size::on_resize;

/// The lines from the evaluation to the outputs of each kind.
pub fn tree(
    context: Context,
    details: Memo<BuildDetails>,
    find: RwSignal<String>,
) -> impl IntoView {
    let wanted = Memo::new(move |_| find.get().trim().to_lowercase());
    let found = Memo::new(move |_| outputs(&details.read(), &wanted.read()));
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
            section(context, kind, own)
        },
    );
    let has_outputs = Memo::new(move |_| !details.read().outputs.is_empty());
    let has_shared =
        Memo::new(move |_| details.read().shared.total > 0 && wanted.read().is_empty());
    let nothing_matches = move || {
        (has_outputs.get() && found.read().is_empty())
            .then(|| view! { <li class="none soft">"No output matches."</li> })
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
            details.build.state,
            details.shared.building.is_empty(),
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
            {move || has_shared.get().then(|| shared(context, details))}
            {sections}
            {nothing_matches}
            <svg class="net" aria-hidden="true"></svg>
        </ul>
    }
}
