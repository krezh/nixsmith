use std::collections::BTreeSet;

use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use nixsmith_core::views::BuildPage;

use super::entries::{Entry, days};
use super::filter::Filter;
use super::older::Older;
use super::row::row;
use crate::clock::use_clock;
use crate::live::Loaded;
use crate::parts::each;

/// The builds by day, with what finds one.
pub fn list(
    filter: Filter,
    builds: Loaded<BuildPage>,
    older: Older,
    branch: Memo<Option<String>>,
) -> impl IntoView {
    let params = use_params_map();
    // Nothing until the first answer.
    let all = Memo::new(move |_| {
        let mut all = builds.get()?.ok()?.builds;
        let oldest = all.last().map_or(i64::MAX, |build| build.id);
        older.builds.with(|older| {
            all.extend(older.range(..oldest).rev().map(|(_, build)| build.clone()));
        });
        Some(all)
    });
    let open = RwSignal::new(BTreeSet::new());
    let days = Memo::new(move |_| {
        let all = all.read();
        days(all.as_deref().unwrap_or_default(), &open.read())
    });
    let now = use_clock().now_once();
    let sections = each(
        move || days.get(),
        |day| day.day,
        move |day| {
            let rows = each(
                move || day.read().entries.clone(),
                Entry::key,
                move |entry| row(entry, branch, open),
            );
            view! {
                <section class="day">
                    <h2>{move || day.read().day.name(now)}</h2>
                    <ul class="log plate">{rows}</ul>
                </section>
            }
        },
    );
    let nothing_matches = move || {
        let nothing = view! { <p class="soft">"No build matches."</p> };
        all.read()
            .as_ref()
            .is_some_and(Vec::is_empty)
            .then_some(nothing)
    };
    let more = move || {
        let first = builds.get().and_then(Result::ok).and_then(|page| page.next);
        let before = older.next.get().unwrap_or(first)?;
        let add = move |_| {
            let repo = params.read_untracked().get("repo").unwrap_or_default();
            older.add(untrack(|| filter.query(&repo)), before);
        };
        Some(view! { <button class="btn more" on:click=add>"Show older builds"</button> })
    };
    view! {
        <div class="find">
            <input
                type="search"
                placeholder="Commit, branch or pull request"
                aria-label="Search builds"
                prop:value=filter.search
                on:input:target=move |event| filter.search.set(event.target().value())
            />
            <select
                aria-label="State"
                on:change:target=move |event| filter.states.set(event.target().value())
            >
                <option value="">"Every state"</option>
                <option value="queued,evaluating,building">"Building"</option>
                <option value="failed">"Failed"</option>
                <option value="succeeded">"Built"</option>
                <option value="not_allowed,cancelled">"Not built"</option>
            </select>
        </div>
        {sections}
        {nothing_matches}
        {more}
    }
}
