use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_params_map};
use nixsmith_core::views::{
    BuildPage, BuildState, BuildSummary, RepoList, RepoSummary, StartBuild,
};
use nixsmith_core::words::{ago, from, outcome, short_commit, time, title};

use crate::api::{self, escape};
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{
    Ask, Dialog, Section, band, blank, each, loading, no_answer, not_found, page, set_title, state,
};
use crate::shown_state::Shown;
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
            list(filter, builds, older).into_any()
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

#[derive(Clone, Copy)]
struct Filter {
    search: RwSignal<String>,
    /// As the API has them, with commas between them.
    states: RwSignal<String>,
}

impl Filter {
    fn query(self, repo: &str) -> String {
        let (repo, search) = (escape(repo), escape(&self.search.get()));
        format!("repo={repo}&state={}&search={search}", self.states.get())
    }
}

/// Builds that do not fit on the first page. Only that one is live.
#[derive(Clone, Copy)]
struct Older {
    builds: RwSignal<BTreeMap<i64, BuildSummary>>,
    /// Where the next page starts, once one was added.
    next: RwSignal<Option<Option<i64>>>,
    /// All that are older than this one are here, down to `next`.
    start: StoredValue<Option<i64>>,
    /// Counts how often everything was forgotten, since answers to earlier questions can still
    /// arrive after that.
    round: StoredValue<u32>,
}

impl Older {
    fn new() -> Self {
        Self {
            builds: RwSignal::new(BTreeMap::new()),
            next: RwSignal::new(None),
            start: StoredValue::new(None),
            round: StoredValue::new(0),
        }
    }

    fn forget(self) {
        self.round.update_value(|round| *round += 1);
        self.start.set_value(None);
        self.builds.set(BTreeMap::new());
        self.next.set(None);
    }

    /// Adds the page after a build.
    fn add(self, query: String, before: i64) {
        self.start.update_value(|start| {
            start.get_or_insert(before);
        });
        let round = self.round.get_value();
        spawn_local(async move {
            if let Some(next) = self.read(round, &query, before).await {
                self.next.try_set(Some(next));
            }
        });
    }

    /// Adds the builds that new ones have moved from the first page, which now ends at `first`.
    fn fill(self, query: String, first: i64) {
        let Some(start) = self.start.get_value().filter(|start| *start < first) else {
            return;
        };
        self.start.set_value(Some(first));
        let round = self.round.get_value();
        spawn_local(async move {
            let mut before = first;
            while before > start {
                match self.read(round, &query, before).await {
                    Some(Some(next)) => before = next,
                    Some(None) => break,
                    None => {
                        // The next change tries again.
                        if self.round.try_get_value() == Some(round) {
                            self.start.set_value(Some(start));
                        }
                        break;
                    }
                }
            }
        });
    }

    /// Returns where the page after this one starts. Nothing if there was no answer, or if it is
    /// not wanted any more.
    async fn read(self, round: u32, query: &str, before: i64) -> Option<Option<i64>> {
        let page = api::read(&format!("builds?{query}&before={before}")).await;
        let page: BuildPage = page.ok()?;
        if self.round.try_get_value() != Some(round) {
            return None;
        }
        let builds = page.builds.into_iter().map(|build| (build.id, build));
        self.builds.try_update(|all| all.extend(builds));
        Some(page.next)
    }
}

fn list(filter: Filter, builds: Loaded<BuildPage>, older: Older) -> impl IntoView {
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
    let rows = each(
        move || all.get().unwrap_or_default(),
        |build| build.id,
        |build| view! { <li>{move || row(build.get())}</li> },
    );
    let nothing_matches = move || {
        let nothing = view! { <li class="none soft">"No build matches."</li> };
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
        Some(view! { <button class="btn line more" on:click=add>"Show older builds"</button> })
    };
    view! {
        <div class="filt">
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
        <ul class="rows">{rows}{nothing_matches}</ul>
        {more}
    }
}

fn row(build: BuildSummary) -> impl IntoView {
    let clock = use_clock();
    let (look, name) = build.state.shown();
    let was_built = build.state != BuildState::NotAllowed;
    let link = format!("/builds/{}", build.id);
    let content = view! {
        {state(look, name)}
        <span class="t">{title(&build)}<small>{outcome(&build)}</small></span>
        <span class="ref">
            {from(&build)}<br /><span class="mono soft">{short_commit(&build).to_owned()}</span>
        </span>
        <span class="num soft">{clock.text(move |now| time(&build, now))}</span>
    };
    match was_built {
        true => view! { <a class="row bld" href=link>{content}</a> }.into_any(),
        false => view! { <div class="row bld">{content}</div> }.into_any(),
    }
}

#[component]
fn StartDialog(
    repo: Memo<String>,
    ask: Ask,
    /// What the field says at first.
    branch: Memo<Option<String>>,
) -> impl IntoView {
    let reference = RwSignal::new(String::new());
    Effect::new(move |_| reference.set(branch.get().unwrap_or_default()));
    let navigate = use_navigate();
    let start = move || {
        let start = StartBuild {
            repo: repo.get_untracked(),
            reference: reference.get_untracked().trim().into(),
        };
        let navigate = navigate.clone();
        let request = async move { api::start_build(&start).await };
        ask.send(request, move |build| {
            navigate(&format!("/builds/{}", build.id), Default::default());
        });
    };
    view! {
        <Dialog ask=ask title="Start a build" no="Close" yes="Start build" on_yes=start>
            <label for="reference">"Branch or commit"</label>
            <input
                id="reference"
                required
                prop:value=reference
                on:input:target=move |event| reference.set(event.target().value())
            />
        </Dialog>
    }
}
