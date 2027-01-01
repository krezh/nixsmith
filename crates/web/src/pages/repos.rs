use leptos::prelude::*;
use nixsmith_core::views::{Activity, BuildState, BuildSummary, RepoList, RepoSummary};
use nixsmith_core::words::{ago, build_state, count, duration, newest, title};

use super::curve::curve;
use crate::api::escape;
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{
    Copy, Section, band, blank, commit_title, each, loading, no_answer, page, set_title,
};
use crate::shown_state::Shown as _;
use crate::viewer::use_viewer;

/// How many builds are in the picture of a repo.
const MOST_BUILDS: usize = 18;

const EXAMPLE: &str = "apiVersion: nixsmith.dev/v1alpha1
kind: Repository
metadata:
  name: nixos-config
spec:
  gitHostRef: {name: github}
  owner: alex
  name: nixos-config
  cacheRef: {name: main}";

#[component]
pub fn Repos() -> impl IntoView {
    set_title(|| "Repos".into());
    let list: Loaded<RepoList> = live(|| ("repos".into(), String::new()));
    let phase = list.phase();
    move || match phase.get() {
        Phase::Loading => loading(Section::Repos).into_any(),
        Phase::Missing | Phase::Failed => {
            let content = no_answer(
                "The repos could not be loaded",
                "The server did not answer. Builds that are running go on without this page.",
                move || list.try_again(),
            );
            page(head("Not loaded"), content).into_any()
        }
        Phase::Found => list.found().map(found).into_any(),
    }
}

fn found(list: Memo<RepoList>) -> impl IntoView {
    let is_empty = Memo::new(move |_| list.read().repos.is_empty());
    let text = move || match list.read().activity {
        _ if is_empty.get() => "Nothing here yet".into(),
        None => "You see the public repos. Log in to see the others.".into(),
        Some(activity) => activity_text(activity),
    };
    let content = move || match is_empty.get() {
        true => nothing().into_any(),
        false => rows(list).into_any(),
    };
    page(head(text), content)
}

fn head(text: impl IntoView) -> impl IntoView {
    let head = view! {
        <div>
            <h1>"Repos"</h1>
            <p class="sub">{text}</p>
        </div>
    };
    band("idle", Section::Repos, head)
}

fn nothing() -> impl IntoView {
    let viewer = use_viewer();
    move || match viewer.is_anonymous() {
        true => {
            let login = view! { <a class="btn" href="/login">"Log in"</a> };
            let text = "Log in to see the repos of this server.";
            blank("No repo is public", text, login).into_any()
        }
        false => {
            let text = "Repos are added in Kubernetes. Apply a Repository resource and it shows \
                        up here, with its first build.";
            let example = view! { <Copy text=EXAMPLE.to_owned() /> };
            blank("No repos yet", text, example).into_any()
        }
    }
}

/// Such as `2 of 2 pods are building, for 1 build. 1 build waits`.
fn activity_text(activity: Activity) -> String {
    let Activity {
        pods,
        max_pods,
        running_builds,
        waiting_builds,
    } = activity;
    let running = match pods {
        0 => "Nothing is being built".into(),
        _ => {
            let are = if pods == 1 { "is" } else { "are" };
            let builds = count(running_builds, "build");
            let limit = count(max_pods, "pod");
            format!("{pods} of {limit} {are} building, for {builds}")
        }
    };
    match waiting_builds {
        0 => running,
        1 => format!("{running}. 1 build waits"),
        waiting => format!("{running}. {} wait", count(waiting, "build")),
    }
}

fn rows(list: Memo<RepoList>) -> impl IntoView {
    let rows = each(
        move || list.read().repos.clone(),
        |repo| repo.name.clone(),
        plate,
    );
    view! { <ul class="repos">{rows}</ul> }
}

fn plate(repo: Memo<RepoSummary>) -> impl IntoView {
    let RepoSummary { name, .. } = repo.get_untracked();
    let place = move || {
        let repo = repo.read();
        let place = [repo.host.clone(), repo.default_branch.clone()];
        place.into_iter().flatten().collect::<Vec<_>>().join(", ")
    };
    let clock = use_clock();
    let last = move || match repo.get().newest {
        Some(build) => {
            let title = title(&build);
            let look = build.state.shown().0.class();
            let text = clock.text(move |now| last_build(&build, now));
            view! {
                <span class="t">{commit_title(&title)}</span>
                <span class=format!("result {look}")>{text}</span>
            }
            .into_any()
        }
        None => view! { <span class="soft">"No builds yet"</span> }.into_any(),
    };
    let history = Memo::new(move |_| {
        let bars = &repo.read().history;
        bars[bars.len().saturating_sub(MOST_BUILDS)..].to_vec()
    });
    let has_history = Memo::new(move |_| !history.read().is_empty());
    let route = move || {
        has_history.get().then(|| {
            let legend = move || match history.read().len() {
                1 => "The last build.".into(),
                count => {
                    format!("The last {count} builds. The higher, the longer it took.")
                }
            };
            view! {
                {curve(history)}
                <span class="soft">{legend}</span>
            }
        })
    };
    let problem = move || {
        let problem = repo.read().problem.is_some();
        problem.then(|| view! { <p class="trouble">"New pushes do not arrive."</p> })
    };
    let href = format!("/repos/{}", escape(&name));
    view! {
        <li class="plate">
            <a class="repo" href=href>
                <div class="top">
                    <div><h2>{name}</h2><div class="soft">{place}</div></div>
                    <div>{last}</div>
                </div>
                {problem}
                {route}
            </a>
        </li>
    }
}

/// Such as `Built in 9 min, 40 min ago`.
fn last_build(build: &BuildSummary, now: i64) -> String {
    let Some(finished) = build.finished_at else {
        return newest(build, now);
    };
    let length = duration(finished - build.started_at);
    let result = match build.state {
        BuildState::Succeeded => format!("Built in {length}"),
        BuildState::Failed => format!("Failed after {length}"),
        state => build_state(state).into(),
    };
    format!("{result}, {}", ago(now - finished))
}
