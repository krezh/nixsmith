use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use nixsmith_core::views::{BuildDetails, BuildState, BuildSummary};
use nixsmith_core::words::{origin, short_commit, summary, title};

use super::actions::{CancelDialog, RetryDialog, buttons};
use super::context::Context;
use super::failure::LogEnds;
use super::tree::tree;
use crate::api::escape;
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{
    Ask, Section, band, commit_title, loading, no_answer, not_found, page, set_title,
};
use crate::shown_state::Shown as _;
use crate::tails::Tails;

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
    let (tails, log_ends) = (Tails::new(), LogEnds::new());
    let find = RwSignal::new(String::new());
    Effect::new(move |_| {
        id.track();
        tails.forget();
        log_ends.forget();
    });
    let is_running = Memo::new(move |_| {
        let state = details
            .get()
            .and_then(Result::ok)
            .map(|details| details.build.state);
        matches!(state, Some(BuildState::Evaluating | BuildState::Building))
    });
    tails.follow(id, is_running);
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
                let started_at = Memo::new(move |_| details.read().build.started_at);
                let context = Context {
                    build: id,
                    started_at,
                    tails,
                    log_ends,
                };
                page(head, tree(context, details, find))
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
    view! {
        <h1>{commit_title(&title(build))}</h1>
        <p class="sub">
            {progress}<br />
            <span class="mono" title=build.commit.clone()>{short_commit(build).to_owned()}</span>
            {origin(build)}
        </p>
    }
}
