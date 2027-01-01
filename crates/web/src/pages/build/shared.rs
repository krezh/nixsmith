use leptos::prelude::*;
use nixsmith_core::views::{BuildDetails, WorkState};
use nixsmith_core::words::{duration, number};

use super::context::Context;
use super::shared_list::{Parts, shared_list};
use super::shared_plate::shared_plate;
use super::slots::Slots;
use crate::arrange::Arranger;
use crate::clock::use_clock;
use crate::parts::{chevron, fold};
use crate::shown_state::Look;

/// A stop with what several outputs need. It closes when all of it is built.
pub fn shared(context: Context, details: Memo<BuildDetails>) -> impl IntoView {
    let all = Memo::new(move |_| shared_list(&details.read()));
    let (arranger, slots) = (Arranger::new(), Slots::new());
    let parts = arranger.follow(move |before| Parts::next(before, &all.read(), slots));
    let look = Memo::new(move |_| shared_look(&details.read()));
    // Nothing closes while the end of the last one is still shown.
    let is_done = Memo::new(move |_| look.get() == Look::Done && parts.read().busy.is_empty());
    let is_flat = RwSignal::new(is_done.get_untracked());
    let is_open = RwSignal::new(!is_done.get_untracked());
    Effect::new(move |was: Option<bool>| {
        let now = is_done.get();
        if was.is_some_and(|was| was != now) {
            is_open.set(!now);
            if !now {
                is_flat.set(false);
            }
        }
        now
    });
    let toggle = move |_| {
        is_flat.set(true);
        is_open.update(|is_open| *is_open = !*is_open);
    };
    let clock = use_clock();
    let about = Memo::new(move |_| {
        let details = details.read();
        let clock = move |start| clock.text(move |now| duration(now - start)).get();
        about(&details, clock)
    });
    let head = move || match is_done.get() {
        true => view! {
            <button class="sh" aria-expanded=move || is_open.get().to_string() on:click=toggle>
                <b>"Shared dependencies"</b>
                <span>{about}</span>
                {chevron()}
            </button>
        }
        .into_any(),
        false => view! {
            <div class="cap"><h2>"Shared dependencies"</h2><p>{about}</p></div>
        }
        .into_any(),
    };
    let plate = move || shared_plate(context, details, all, parts, slots, arranger, is_flat);
    view! {
        <li data-look=move || look.get().class()>
            <i class="stop"></i>
            <div class="shared" class:open=is_open>
                {head}
                {fold(move || is_open.get(), plate)}
            </div>
        </li>
    }
}

/// Such as `17 of 38 built, running for 12 min`. `clock` says how long ago something was.
fn about(details: &BuildDetails, clock: impl FnOnce(i64) -> String) -> String {
    let shared = &details.shared;
    let (built, total) = (number(shared.succeeded), number(shared.total));
    let all = details.shared_derivations.iter();
    let failed = all
        .filter(|shared| shared.details.state == WorkState::Failed)
        .count();
    let failed = match failed {
        0 => String::new(),
        failed => format!("{failed} failed, "),
    };
    let period = shared.period;
    match (shared_look(details), period.started_at, period.finished_at) {
        (Look::Done, Some(start), Some(end)) => {
            format!("{total} built in {}", duration(end - start))
        }
        (Look::Done, ..) => format!("{total} built"),
        (Look::Running, Some(start), _) => {
            format!("{built} of {total} built, running for {}", clock(start))
        }
        _ => format!("{failed}{built} of {total} built"),
    }
}

pub fn shared_look(details: &BuildDetails) -> Look {
    let shared = &details.shared;
    match shared.period.finished_at {
        _ if shared.failed > 0 => Look::Bad,
        _ if !shared.building.is_empty() => Look::Running,
        _ if shared.succeeded == shared.total => Look::Done,
        finished_at if finished_at.or(details.build.finished_at).is_some() => Look::Off,
        _ => Look::Waiting,
    }
}
