use leptos::prelude::*;
use leptos_router::NavigateOptions;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use nixsmith_core::StorePath;
use nixsmith_core::views::{BuildDetails, BuildState, DerivationDetails, WorkState};
use nixsmith_core::words::{OutputName, duration, title};

use super::choice::{choice, sort};
use super::lines::{Lines, LogState};
use crate::api::{Problem, escape};
use crate::clock::use_clock;
use crate::live::{Loaded, live};
use crate::parts::{Section, band, blank, loading, no_answer, not_found, page, set_title};
use crate::shown_state::{Look, Shown};

fn use_build() -> (Memo<i64>, Loaded<BuildDetails>) {
    let params = use_params_map();
    let id = Memo::new(move |_| {
        let id = params.read().get("build");
        id.and_then(|id| id.parse::<i64>().ok()).unwrap_or(0)
    });
    (
        id,
        live(move || (format!("builds/{}", id.get()), String::new())),
    )
}

/// What the evaluation of the flake printed.
#[component]
pub fn EvaluationLog() -> impl IntoView {
    set_title(|| "Evaluation".into());
    let (id, build) = use_build();
    let state = RwSignal::new(LogState::Loading);
    let current = Memo::new(move |_| {
        let details = build.get()?.ok()?;
        let (look, what) = match details.build.state {
            BuildState::Queued => (Look::Waiting, "Waiting for a free pod"),
            BuildState::Evaluating => (Look::Running, "Evaluating the flake"),
            BuildState::Failed if details.outputs.is_empty() => (Look::Bad, "Failed"),
            _ => (Look::Done, "Evaluated"),
        };
        Some((look, what, details.evaluation.unwrap_or_default()))
    });
    let head = move || {
        let look = move || current.get().map_or(Look::Off, |(look, ..)| look);
        let text = move || {
            let (look, what, period) = current.get()?;
            Some(with_time(what, look, period.started_at, period.finished_at))
        };
        head(id, build, look, "Evaluation", text)
    };
    let lines = move || {
        let path = format!("builds/{}/logs/evaluation", id.get());
        view! {
            <div class="logw alone">
                <div><Lines path=path state=state />{move || no_lines(state.get(), None)}</div>
            </div>
        }
    };
    let is_missing = Memo::new(move |_| matches!(build.get(), Some(Err(Problem::NotFound))));
    move || match is_missing.get() {
        true => not_found().into_any(),
        false => page(head(), lines).into_any(),
    }
}

/// The logs of what is built for one output, or for the whole build.
#[component]
pub fn Logs() -> impl IntoView {
    let (id, build) = use_build();
    let query = use_query_map();
    let output = Memo::new(move |_| query.read().get("output"));
    let derivations: Loaded<Vec<DerivationDetails>> = live(move || {
        let output = output
            .get()
            .map(|output| format!("?output={}", escape(&output)));
        let path = format!("builds/{}/derivations", id.get());
        (path, output.unwrap_or_default())
    });
    let sorted = Memo::new(move |_| {
        let mut found = derivations.get()?.ok()?;
        sort(&mut found);
        Some(found)
    });
    // Stays with the first one, also when another one is being built.
    let chosen = Memo::new(move |previous: Option<&Option<String>>| {
        let wanted = query.read().get("derivation");
        let previous = previous.cloned().flatten();
        let all = sorted.get().unwrap_or_default();
        let is_there = |path: &String| all.iter().any(|d| d.derivation == *path);
        // Anyone can make a link with something else in it.
        wanted
            .filter(|wanted| wanted.parse::<StorePath>().is_ok())
            .or(previous.filter(is_there))
            .or_else(|| all.first().map(|first| first.derivation.clone()))
    });
    let current = Memo::new(move |_| {
        let chosen = chosen.get()?;
        sorted.get()?.into_iter().find(|d| d.derivation == chosen)
    });
    set_title(move || current.get().map_or("Log".into(), |current| current.name));

    let navigate = use_navigate();
    let choose = move |derivation: String| {
        let output = output.get_untracked();
        let output = output.map(|output| format!("output={}&", escape(&output)));
        let (id, output) = (id.get_untracked(), output.unwrap_or_default());
        let derivation = escape(&derivation);
        let options = NavigateOptions {
            replace: true,
            scroll: false,
            ..NavigateOptions::default()
        };
        navigate(
            &format!("/builds/{id}/logs?{output}derivation={derivation}"),
            options,
        );
    };
    let output = Memo::new(move |_| Some(OutputName::read(&output.get()?).name));
    let head = move || {
        let look = move || {
            let current = current.read();
            current.as_ref().map_or(Look::Off, |c| c.state.shown().0)
        };
        let name = move || match current.get() {
            Some(current) => current.name,
            None => output.get().unwrap_or("Logs".into()),
        };
        let text = move || current.get().map(|current| about(output.get(), current));
        head(id, build, look, name, text)
    };
    let state = RwSignal::new(LogState::Loading);
    let lines = move || {
        let chosen = chosen.get()?;
        state.set(LogState::Loading);
        let path = format!("builds/{}/logs/{}", id.get(), escape(&chosen));
        Some(view! { <Lines path=path state=state /> })
    };
    let current_state = Memo::new(move |_| current.get().map(|current| current.state));
    let all = move || sorted.get().unwrap_or_default();
    let phase = Memo::new(move |_| match (build.get(), derivations.get()) {
        (Some(Err(Problem::NotFound)), _) | (_, Some(Err(Problem::NotFound))) => Phase::Missing,
        (Some(Err(_)), _) | (_, Some(Err(_))) => Phase::Failed,
        (None, _) | (_, None) => Phase::Loading,
        (_, Some(Ok(found))) if found.is_empty() => Phase::Nothing,
        _ => Phase::Found,
    });
    let again = move || {
        build.try_again();
        derivations.try_again();
    };
    let failed_head = || {
        let head = view! { <div><h1>"Log"</h1></div> };
        band("idle", Section::Repos, head)
    };
    move || match phase.get() {
        Phase::Loading => loading(Section::Repos).into_any(),
        Phase::Missing => not_found().into_any(),
        Phase::Failed => {
            let title = "The log could not be loaded";
            let text = "The server did not answer. The build goes on without this page.";
            page(failed_head(), no_answer(title, text, again)).into_any()
        }
        Phase::Nothing => {
            let text = "Everything for it came from a cache, or it could not be evaluated.";
            page(head(), blank("There is no log", text, ())).into_any()
        }
        Phase::Found => {
            let content = view! {
                <div class="logw">
                    {choice(all, chosen, choose.clone())}
                    <div>{lines}{move || no_lines(state.get(), current_state.get())}</div>
                </div>
            };
            page(head(), content).into_any()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Loading,
    Missing,
    Failed,
    Nothing,
    Found,
}

fn head(
    id: Memo<i64>,
    build: Loaded<BuildDetails>,
    look: impl Fn() -> Look + Send + Sync + 'static,
    name: impl IntoView,
    text: impl IntoView,
) -> impl IntoView {
    let crumb = Memo::new(move |_| {
        let build = build.get()?.ok()?.build;
        Some(format!("{}, {}", build.repo, title(&build)))
    });
    let head = view! {
        <div>
            <a class="crumb" href=move || format!("/builds/{}", id.get())>{crumb}</a>
            <h1>{name}</h1>
            <p class="sub">{text}</p>
        </div>
    };
    band(Memo::new(move |_| look().band()), Section::Repos, head)
}

/// Such as `For mars, running for 38 min on worker-2`.
fn about(output: Option<String>, current: DerivationDetails) -> impl IntoView {
    let output = output.map(|output| format!("For {output}, "));
    let (look, _) = current.state.shown();
    let what = match current.state {
        WorkState::Waiting => "waiting for a free pod",
        WorkState::Building => "running",
        WorkState::Succeeded => "built",
        WorkState::Failed => "failed",
        WorkState::DependencyFailed => "not built, because something it needs failed",
        WorkState::Cancelled => "cancelled",
        WorkState::Skipped => "not built",
    };
    let node = current.node.filter(|_| look != Look::Waiting);
    let node = node.map(|node| format!(" on {node}"));
    view! { {output}{with_time(what, look, current.started_at, current.finished_at)}{node} }
}

/// Adds for how long it runs, or how long it took.
fn with_time(
    what: &'static str,
    look: Look,
    start: Option<i64>,
    end: Option<i64>,
) -> impl IntoView {
    use_clock().text(move |now| match (start, end) {
        (Some(start), None) if look == Look::Running => {
            format!("{what} for {}", duration(now - start))
        }
        (Some(start), Some(end)) if look == Look::Bad => {
            format!("{what} after {}", duration(end - start))
        }
        (Some(start), Some(end)) => format!("{what} in {}", duration(end - start)),
        _ => what.into(),
    })
}

/// What to say in place of the lines.
fn no_lines(log: LogState, derivation: Option<WorkState>) -> Option<impl IntoView> {
    let (title, text) = match (log, derivation) {
        (LogState::Lines, _) => return None,
        (LogState::Loading, _) => {
            let block = view! { <div class="sk" style="height:min(62vh,600px)"></div> };
            return Some(block.into_any());
        }
        (LogState::Waiting, _) => (
            "No output yet",
            "The log starts as soon as a pod begins with it. This page updates by itself.",
        ),
        (LogState::Empty, Some(WorkState::DependencyFailed)) => (
            "It was not built",
            "Something that it needs failed. The logs of what failed are first in the list.",
        ),
        (LogState::Empty, Some(WorkState::Cancelled | WorkState::Skipped)) => (
            "It was not built",
            "The build ended before a pod began with it.",
        ),
        (LogState::Empty, _) => ("The log is empty", "It ended without printing anything."),
    };
    Some(blank(title, text, ()).into_any())
}
