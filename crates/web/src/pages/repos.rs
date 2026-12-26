use leptos::prelude::*;
use nixsmith_core::views::{Activity, BuildBar, RepoList, RepoSummary};
use nixsmith_core::words::{count, newest, title};

use crate::api::escape;
use crate::clock::use_clock;
use crate::live::{Loaded, Phase, live};
use crate::parts::{Copy, Section, band, blank, each, loading, no_answer, page, set_title, state};
use crate::shown_state::{Look, Shown};
use crate::viewer::use_viewer;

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
        |repo| view! { <li>{move || row(repo.get())}</li> },
    );
    view! {
        <ul class="rows">{rows}</ul>
        <p class="soft legend">
            "Each bar is a build of the main branch, newest on the right. The higher, the longer it took."
        </p>
    }
}

fn row(repo: RepoSummary) -> impl IntoView {
    let clock = use_clock();
    let place = [repo.host.clone(), repo.default_branch.clone()];
    let place: Vec<String> = place.into_iter().flatten().collect();
    let newest = match repo.newest {
        Some(build) => {
            let (look, name) = build.state.shown();
            let title = title(&build);
            let text = clock.text(move |now| newest(&build, now));
            view! {
                <span>
                    {state(look, name)}<br />
                    <span class="soft">{title}<br />{text}</span>
                </span>
            }
            .into_any()
        }
        None => view! { <span class="soft">"No builds yet"</span> }.into_any(),
    };
    let link = format!("/repos/{}", escape(&repo.name));
    view! {
        <a class="row repo" href=link>
            <span class="t">{repo.name}<small>{place.join(", ")}</small></span>
            {newest}
            {history(repo.history, repo.default_branch.unwrap_or_default())}
        </a>
    }
}

fn history(bars: Vec<BuildBar>, branch: String) -> impl IntoView {
    let now = use_clock().now_once();
    let length = |bar: &BuildBar| (bar.finished_at.unwrap_or(now) - bar.started_at).max(0);
    let longest = bars.iter().map(length).max().unwrap_or(0).max(1);
    let looks: Vec<(Look, i64)> = bars
        .iter()
        .map(|bar| (bar.state.shown().0, 18 + 80 * length(bar) / longest))
        .collect();
    let failed = looks.iter().filter(|(look, _)| *look == Look::Bad).count();
    let label = format!(
        "Last {} of {branch}, {failed} failed. Height is duration",
        count(bars.len() as u64, "build"),
    );
    let bars = looks.into_iter().map(|(look, height)| {
        view! { <i class=look.class() style=format!("height:{height}%")></i> }
    });
    view! { <span class="hist" role="img" aria-label=label>{bars.collect_view()}</span> }
}
