use std::collections::BTreeSet;

use leptos::prelude::*;
use nixsmith_core::views::{BuildState, BuildSummary};
use nixsmith_core::words::{
    build_state, built_so_far, count, first_line, from, split_number, time, title,
};

use super::entries::Entry;
use crate::clock::use_clock;
use crate::day::time_of_day;
use crate::parts::commit_title;
use crate::shown_state::Shown as _;

pub fn row(
    entry: Memo<Entry>,
    branch: Memo<Option<String>>,
    open: RwSignal<BTreeSet<i64>>,
) -> impl IntoView {
    let class = move || match &*entry.read() {
        Entry::Build { build, .. } => build.state.shown().0.class(),
        Entry::Cancelled { .. } => "off",
    };
    let content = move || match entry.get() {
        Entry::Build {
            build,
            pull_request,
        } => one(*build, pull_request.as_deref(), branch.get()).into_any(),
        Entry::Cancelled {
            ids,
            started_at,
            were_replaced,
        } => {
            let count = count(ids.len() as u64, "build");
            let text = match were_replaced {
                true => format!("{count} cancelled, newer commits replaced them"),
                false => format!("{count} cancelled"),
            };
            let show = move |_| open.update(|open| open.extend(&ids));
            view! {
                <span class="rail"><i class="stop"></i></span>
                <button class="more" on:click=show>{text}</button>
                <span class="num">{time_of_day(started_at)}</span>
            }
            .into_any()
        }
    };
    view! { <li class=class>{content}</li> }
}

fn one(
    build: BuildSummary,
    merged: Option<&BuildSummary>,
    branch: Option<String>,
) -> impl IntoView + use<> {
    let whole_title = title(&build);
    let number = split_number(&whole_title).1;
    let name = match build.state {
        // There is nothing else to see about it.
        BuildState::NotAllowed => {
            view! { <span class="t">{commit_title(&whole_title)}</span> }.into_any()
        }
        _ => {
            let href = format!("/builds/{}", build.id);
            view! { <a class="t" href=href>{commit_title(&whole_title)}</a> }.into_any()
        }
    };
    let (state, more) = result(&build);
    // The default branch is not worth a word.
    let from = Some(from(&build)).filter(|from| !from.is_empty() && Some(from) != branch.as_ref());
    let from = number.map(|number| format!("#{number}")).or(from);
    let warnings = (build.warnings > 0)
        .then(|| view! { <span class="warn">{count(build.warnings, "warning")}</span> });
    let start = time_of_day(build.started_at);
    let length = {
        let build = build.clone();
        use_clock().text(move |now| match build.state {
            BuildState::Queued => String::new(),
            _ => time(&build, now),
        })
    };
    view! {
        <span class="rail"><i class="stop"></i>{merged.map(side_line)}</span>
        {name}
        <span class="num length">{length}</span>
        <span class="num">{start}</span>
        <span class="m">
            <span><b>{state}</b>{more}</span>
            {warnings}
            <span class="from">{from}</span>
        </span>
    }
}

/// The pull request that came in with a commit.
fn side_line(merged: &BuildSummary) -> impl IntoView + use<> {
    let what = from(merged);
    let text = match merged.state {
        BuildState::NotAllowed => {
            let reason = merged.reason.as_deref().map(first_line);
            let reason = reason.unwrap_or_else(|| "Its author may not build".into());
            format!("{what} was not built: {reason}")
        }
        state => format!("{what}: {}", build_state(state)),
    };
    let label = text.clone();
    view! {
        <svg viewBox="0 0 44 34" role="img" aria-label=label>
            <path d="M8 0L32 22" />
            <circle cx="36" cy="25" r="7"><title>{text}</title></circle>
        </svg>
    }
}

/// What came out, and more about it.
fn result(build: &BuildSummary) -> (String, String) {
    let outputs = &build.outputs;
    let reason = build.reason.as_deref().map(first_line);
    // Goes on after a comma.
    let lower = |text: String| {
        let mut letters = text.chars();
        let first = letters.next().into_iter().flat_map(char::to_lowercase);
        first.chain(letters).collect::<String>()
    };
    let with_reason = |state: &str| {
        let reason = reason.clone().map(lower).unwrap_or_default();
        match reason.strip_prefix(&state.to_lowercase()) {
            Some(rest) => (state.to_owned(), rest.to_owned()),
            None if reason.is_empty() => (state.to_owned(), String::new()),
            None => (state.to_owned(), format!(", {reason}")),
        }
    };
    match build.state {
        BuildState::Queued => ("Waiting for a free pod".into(), String::new()),
        BuildState::Evaluating => ("Evaluating the flake".into(), String::new()),
        BuildState::Building => ("Building".into(), format!(", {}", built_so_far(build))),
        BuildState::Succeeded if outputs.total == 0 => ("Nothing to build".into(), String::new()),
        BuildState::Succeeded => {
            let built = outputs.total.saturating_sub(outputs.in_cache);
            match (built, outputs.in_cache) {
                (0, cached) => (format!("{cached} from the cache"), String::new()),
                (built, 0) => (format!("{built} built"), String::new()),
                (built, cached) => (
                    format!("{built} built"),
                    format!(", {cached} from the cache"),
                ),
            }
        }
        BuildState::Failed if outputs.failed > 0 => {
            let text = format!("{} of {} failed", outputs.failed, outputs.total);
            (text, String::new())
        }
        BuildState::Failed => with_reason("Failed"),
        BuildState::Cancelled => with_reason("Cancelled"),
        BuildState::NotAllowed => with_reason("Not built"),
    }
}
