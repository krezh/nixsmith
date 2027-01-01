use leptos::prelude::*;
use nixsmith_core::views::Period;
use nixsmith_core::words::stopwatch;

use super::context::Context;
use super::failure::log_end;
use super::job::Job;
use super::shared_list::Shared;
use super::texts::{several, took};
use crate::clock::use_clock;
use crate::shown_state::Look;

/// One that is being built, or was.
pub fn shared_job(shared: Memo<Shared>) -> Job {
    let first = shared.get_untracked();
    let derivation = first.details.derivation.clone();
    let look = Memo::new(move |_| shared.read().look());
    let clock = use_clock();
    let time = Memo::new(move |_| {
        let details = &shared.read().details;
        let (started_at, finished_at) = (details.started_at, details.finished_at);
        match (look.get(), started_at) {
            (Look::Running, Some(start)) => clock.text(move |now| stopwatch(now - start)).get(),
            (Look::Running, None) => String::new(),
            _ => took(
                "Built",
                Period {
                    started_at,
                    finished_at,
                },
            ),
        }
    });
    Job {
        key: derivation.clone(),
        name: first.details.name.clone(),
        title: title(shared).into_any(),
        look,
        time,
        log: Memo::new(move |_| Some(derivation.clone())),
        output: None,
    }
}

/// One without a log.
pub fn quiet(shared: Memo<Shared>, class: &'static str, text: &'static str) -> impl IntoView {
    view! {
        <li class=format!("cell {class}")>
            <div class="row"><b>{title(shared)}</b><span>{text}</span></div>
        </li>
    }
}

/// One that failed, with the end of its log.
pub fn failed(context: Context, shared: Memo<Shared>) -> impl IntoView {
    let derivation = shared.get_untracked().details.derivation;
    view! {
        <ul class="cells pkgs">{quiet(shared, "bad", "Failed")}</ul>
        <div class="why">{log_end(context, None, &derivation, "The build of it failed".into())}</div>
    }
}

/// Its name, and for whom it is.
fn title(shared: Memo<Shared>) -> impl IntoView {
    let name = shared.get_untracked().details.name;
    let about = move || {
        let needed_by = &shared.read().needed_by;
        (!needed_by.is_empty()).then(|| {
            view! { <small title=needed_by.join(", ")>"for "{several(needed_by, needed_by.len())}</small> }
        })
    };
    view! { {name}{about} }
}
