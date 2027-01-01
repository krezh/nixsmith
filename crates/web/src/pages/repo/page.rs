use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use nixsmith_core::views::{BuildPage, RepoList, RepoSummary};
use nixsmith_core::words::ago;

use super::filter::Filter;
use super::list::list;
use super::older::Older;
use super::start::StartDialog;
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{Ask, Section, band, blank, loading, no_answer, not_found, page, set_title};
use crate::viewer::use_viewer;

#[component]
pub fn Repo() -> impl IntoView {
    let params = use_params_map();
    let name = Memo::new(move |_| params.read().get("repo").unwrap_or_default());
    set_title(move || name.get());
    let repos: Loaded<RepoList> = live(|| ("repos".into(), String::new()));
    let filter = Filter {
        search: RwSignal::new(String::new()),
        states: RwSignal::new(String::new()),
    };
    let builds: Loaded<BuildPage> = live(move || {
        let query = filter.query(&name.get());
        ("builds".into(), format!("?{query}"))
    });
    let older = Older::new();
    Effect::new(move |_| {
        let first = builds.get().and_then(Result::ok).and_then(|page| page.next);
        if let Some(first) = first {
            older.fill(untrack(|| filter.query(&name.get())), first);
        }
    });
    // The older ones belong to the filter that was used.
    Effect::new(move |_| {
        name.track();
        filter.search.track();
        filter.states.track();
        older.forget();
    });
    let ask = Ask::new();
    let repo = Memo::new(move |_| {
        let list = repos.get()?.ok()?;
        list.repos.into_iter().find(|repo| repo.name == name.get())
    });
    let branch = Memo::new(move |_| repo.get().and_then(|repo| repo.default_branch));
    let (phase, builds_phase) = (repos.phase(), builds.phase());
    let is_missing = Memo::new(move |_| phase.get() == Phase::Found && repo.read().is_none());
    let has_builds = Memo::new(move |_| repo.read().as_ref().is_some_and(|r| r.newest.is_some()));
    let content = move || {
        if phase.get() == Phase::Failed || builds_phase.get() == Phase::Failed {
            let again = move || {
                repos.try_again();
                builds.try_again();
            };
            let title = "The builds could not be loaded";
            no_answer(title, "The server did not answer.", again).into_any()
        } else if has_builds.get() {
            list(filter, builds, older, branch).into_any()
        } else {
            nothing(branch, ask).into_any()
        }
    };
    let content = move || match phase.get() {
        Phase::Loading => loading(Section::Repos).into_any(),
        _ if is_missing.get() => not_found().into_any(),
        _ => {
            let note = move || repo.read().as_ref().and_then(problem);
            page(head(name, repo, ask), view! { {note}{content} }).into_any()
        }
    };
    view! {
        {content}
        <StartDialog repo=name ask=ask branch=branch />
    }
}

fn head(name: Memo<String>, repo: Memo<Option<RepoSummary>>, ask: Ask) -> impl IntoView {
    let viewer = use_viewer();
    let start = move || {
        viewer.may_act().then(|| {
            view! {
                <div class="acts">
                    <button class="btn" on:click=move |_| ask.open()>"Start a build"</button>
                </div>
            }
        })
    };
    let head = view! {
        <div>
            <a class="crumb" href="/">"Repos"</a>
            <h1>{name}</h1>
            <p class="sub">{move || repo.read().as_ref().map(about)}</p>
        </div>
        {start}
    };
    band("idle", Section::Repos, head)
}

/// Such as `GitHub, builds main`.
fn about(repo: &RepoSummary) -> String {
    let branches = match &repo.branches {
        Some(branches) => Some(branches.join(", ")),
        None => repo.default_branch.clone(),
    };
    let builds = branches.map(|branches| format!("builds {branches}"));
    let parts: Vec<String> = [repo.host.clone(), builds].into_iter().flatten().collect();
    parts.join(", ")
}

fn problem(repo: &RepoSummary) -> Option<impl IntoView + use<>> {
    let problem = repo.problem.clone()?;
    let clock = use_clock();
    let checked = problem.checked_at.map(|checked| {
        let text = clock.text(move |now| format!("Checked {}", ago(now - checked)));
        view! { <span class="soft">{text}</span> }
    });
    Some(view! {
        <div class="note bad">
            <p><b>"New pushes do not arrive."</b>" "{problem.message}</p>
            {checked}
        </div>
    })
}

fn nothing(branch: Memo<Option<String>>, ask: Ask) -> impl IntoView {
    let viewer = use_viewer();
    move || {
        let push = match branch.get() {
            Some(branch) => format!("The next push to {branch} starts a build"),
            None => "The next push starts a build".into(),
        };
        let may_act = viewer.may_act();
        let end = if may_act { ", or start one now." } else { "." };
        let start = may_act.then(|| {
            view! { <button class="btn" on:click=move |_| ask.open()>"Start a build"</button> }
        });
        blank("No builds yet", format!("{push}{end}"), start)
    }
}
