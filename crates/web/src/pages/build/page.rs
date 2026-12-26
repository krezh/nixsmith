use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use nixsmith_core::views::{BuildDetails, BuildSummary};
use nixsmith_core::words::{origin, percent, short_commit, summary, title};

use super::actions::{CancelDialog, RetryDialog, buttons};
use super::track::{Shown, track};
use crate::api::escape;
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{Ask, Section, band, loading, no_answer, not_found, page, set_title};
use crate::shown_state::Shown as _;

#[component]
pub fn Build() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| {
        let id = params.read().get("build");
        id.and_then(|id| id.parse::<i64>().ok()).unwrap_or(0)
    });
    let details: Loaded<BuildDetails> =
        live(move || (format!("builds/{}", id.get()), String::new()));
    set_title(move || match details.get() {
        Some(Ok(details)) => title(&details.build),
        _ => "Build".into(),
    });
    let (cancel, retry) = (Ask::new(), Ask::new());
    let shown = StoredValue::new(Shown::new());
    Effect::new(move |_| {
        id.track();
        shown.get_value().forget();
    });
    let phase = details.phase();
    let content = move || match phase.get() {
        Phase::Loading => loading(Section::Repos).into_any(),
        Phase::Missing => not_found().into_any(),
        Phase::Failed => {
            let title = "The build could not be loaded";
            let text = "The server did not answer. The build goes on without this page.";
            let head = band(
                "idle",
                Section::Repos,
                view! { <div><h1>"Build"</h1></div> },
            );
            page(head, no_answer(title, text, move || details.try_again())).into_any()
        }
        Phase::Found => {
            let content = details.found().map(|details| {
                let build = Memo::new(move |_| details.with(|details| details.build.clone()));
                let head = head(build, cancel, retry);
                page(head, track(details, shown.get_value()))
            });
            content.into_any()
        }
    };
    view! {
        {content}
        <CancelDialog id=id ask=cancel />
        <RetryDialog id=id ask=retry />
    }
}

fn head(build: Memo<BuildSummary>, cancel: Ask, retry: Ask) -> impl IntoView {
    let state = Memo::new(move |_| build.with(|build| build.state));
    let class = Memo::new(move |_| state.get().shown().0.band());
    let repo = Memo::new(move |_| build.with(|build| build.repo.clone()));
    let link = move || format!("/repos/{}", escape(&repo.get()));
    let head = view! {
        <div>
            <a class="crumb" href=link>{repo}</a>
            {move || build.with(texts)}
        </div>
        {buttons(state, cancel, retry)}
    };
    band(class, Section::Repos, head)
}

fn texts(build: &BuildSummary) -> impl IntoView + use<> {
    let progress = {
        let build = build.clone();
        use_clock().text(move |now| summary(&build, now))
    };
    let bar = percent(build).map(|percent| {
        view! {
            <div
                class="bar"
                role="progressbar"
                aria-label="Outputs that are done"
                aria-valuenow=percent
                aria-valuemin="0"
                aria-valuemax="100"
            >
                <i style=format!("width:{percent}%")></i>
            </div>
        }
    });
    view! {
        <h1>{title(build)}</h1>
        <p class="sub">
            <span class="mono" title=build.commit.clone()>{short_commit(build).to_owned()}</span>
            {origin(build)}{progress}
        </p>
        {bar}
    }
}
