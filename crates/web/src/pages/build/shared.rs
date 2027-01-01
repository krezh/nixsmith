use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, Progress};
use nixsmith_core::words::{duration, number, stopwatch};

use super::context::Context;
use super::steps::steps;
use crate::clock::use_clock;
use crate::shown_state::Look;

/// A stop with what several outputs need.
pub fn shared(context: Context, details: Memo<BuildDetails>) -> impl IntoView {
    let progress = Memo::new(move |_| details.read().shared.clone());
    let look =
        Memo::new(move |_| look(&progress.read(), details.read().build.finished_at.is_some()));
    let clock = use_clock();
    let about = Memo::new(move |_| {
        let progress = progress.read();
        let (done, total) = (number(progress.succeeded), number(progress.total));
        let period = progress.period;
        let time = match (look.get(), period.started_at, period.finished_at) {
            (Look::Running, Some(start), _) => {
                let time = clock.text(move |now| stopwatch(now - start)).get();
                format!(", running for {time}")
            }
            (Look::Done, Some(start), Some(end)) => format!(" in {}", duration(end - start)),
            _ => String::new(),
        };
        let what = match look.get() {
            Look::Done => format!("{total} built"),
            _ if progress.failed > 0 => {
                format!(
                    "{done} of {total} built, {} failed",
                    number(progress.failed)
                )
            }
            _ => format!("{done} of {total} built"),
        };
        format!("{what}{time}. Several outputs need them, so they are built once for all")
    });
    let has_steps = Memo::new(move |_| matches!(look.get(), Look::Running | Look::Bad));
    let plate = move || {
        has_steps.get().then(|| {
            view! { <div class="plate">{steps(context, None, progress)}</div> }
        })
    };
    view! {
        <li data-look=move || look.get().class()>
            <i class="stop"></i>
            <div class="cap"><h2>"Shared dependencies"</h2><p>{about}</p></div>
            {plate}
        </li>
    }
}

fn look(shared: &Progress, is_over: bool) -> Look {
    match shared {
        Progress { failed: 1.., .. } => Look::Bad,
        Progress { building, .. } if !building.is_empty() => Look::Running,
        _ if shared.succeeded == shared.total => Look::Done,
        _ if is_over || shared.period.finished_at.is_some() => Look::Off,
        _ => Look::Waiting,
    }
}
