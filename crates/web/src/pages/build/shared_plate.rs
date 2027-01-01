use std::collections::HashMap;

use leptos::prelude::*;
use nixsmith_core::views::BuildDetails;
use nixsmith_core::words::number;

use super::context::Context;
use super::job::job;
use super::shared_cells::{failed, quiet, shared_job};
use super::shared_list::{Hidden, Parts, Shared};
use crate::arrange::Arranger;
use crate::parts::{chevron, each, fold};

/// The cells of everything that is shared. `is_flat` shows what was built without a button.
pub fn shared_plate(
    context: Context,
    details: Memo<BuildDetails>,
    all: Memo<Vec<Shared>>,
    parts: RwSignal<Parts>,
    slots: super::slots::Slots,
    arranger: Arranger,
    is_flat: RwSignal<bool>,
) -> impl IntoView {
    let by_key = Memo::new(move |_| {
        let all = all.get().into_iter();
        let all = all.map(|shared| (shared.details.derivation.clone(), shared));
        all.collect::<HashMap<String, Shared>>()
    });
    let pick = move |part: fn(&Parts) -> &Vec<String>| {
        move || {
            let by_key = by_key.read();
            let parts = parts.read();
            let found = part(&parts).iter().filter_map(|key| by_key.get(key));
            found.cloned().collect::<Vec<Shared>>()
        }
    };
    let key = |shared: &Shared| shared.details.derivation.clone();
    let hidden = Memo::new(move |_| Hidden::of(&details.read()));
    let count = move |part: fn(&Parts) -> &Vec<String>, hidden_part: fn(&Hidden) -> u64| {
        Memo::new(move |_| part(&parts.read()).len() as u64 + hidden_part(&hidden.read()))
    };

    let bad = each(pick(|parts| &parts.failed), key, move |shared| {
        failed(context, shared)
    });
    let busy = each(pick(|parts| &parts.busy), key, move |shared| {
        job(context, arranger, Some(slots), shared_job(shared))
    });
    let next = each(pick(|parts| &parts.next), key, |shared| {
        quiet(shared, "wait", "Waiting")
    });

    let waiting = count(|parts| &parts.waiting, |hidden| hidden.waiting);
    let waiting_title = move || match waiting.get() {
        1 => "1 more is waiting".to_owned(),
        count => format!("{} more are waiting", number(count)),
    };
    let waiting_list = move || {
        let rows = each(pick(|parts| &parts.waiting), key, |shared| {
            quiet(shared, "wait", "Waiting")
        });
        list(context, rows, move || hidden.read().waiting)
    };
    let not_built = count(|parts| &parts.not_built, |hidden| hidden.not_built);
    let not_built_title = move || {
        let by_key = by_key.read();
        let parts = parts.read();
        let count = not_built.get();
        let (were, they, need) = match count {
            1 => ("was", "it", "needs"),
            _ => ("were", "they", "need"),
        };
        let why = match parts.failed.as_slice() {
            [] => String::new(),
            [only] if let Some(only) = by_key.get(only) => {
                format!(", because {they} {need} {}", only.details.name)
            }
            _ => format!(", because something that {they} {need} failed"),
        };
        format!("{} {were} not built{why}", number(count))
    };
    let not_built_list = move || {
        let rows = each(pick(|parts| &parts.not_built), key, |shared| {
            quiet(shared, "off", "Not built")
        });
        list(context, rows, move || hidden.read().not_built)
    };
    let built = count(|parts| &parts.built, |hidden| hidden.built);
    let built_list = move || {
        let rows = each(pick(|parts| &parts.built), key, move |shared| {
            job(context, arranger, None, shared_job(shared))
        });
        list(context, rows, move || hidden.read().built)
    };
    let built_part = move || match is_flat.get() {
        true => built_list().into_any(),
        false => more(
            built,
            move || format!("{} built", number(built.get())),
            built_list,
        )
        .into_any(),
    };
    view! {
        <div class="plate" node_ref=arranger.inside>
            {bad}
            <ul class="cells jobs" data-arranged="rolls">{busy}</ul>
            <ul class="cells pkgs next" data-arranged="rolls">{next}</ul>
            {more(waiting, waiting_title, waiting_list)}
            {more(not_built, not_built_title, not_built_list)}
            {built_part}
        </div>
    }
}

/// Opens the others of one kind, if there are any.
fn more<V: IntoView + 'static>(
    count: Memo<u64>,
    title: impl Fn() -> String + Copy + Send + Sync + 'static,
    content: impl Fn() -> V + Copy + Send + 'static,
) -> impl IntoView {
    let is_open = RwSignal::new(false);
    let has_any = Memo::new(move |_| count.get() > 0);
    move || {
        has_any.get().then(|| {
            view! {
                <div class="more" class:open=is_open>
                    <button
                        class="sh"
                        aria-expanded=move || is_open.get().to_string()
                        on:click=move |_| is_open.update(|is_open| *is_open = !*is_open)
                    >
                        <b>{title}</b>
                        {chevron()}
                    </button>
                    {fold(move || is_open.get(), content)}
                </div>
            }
        })
    }
}

fn list(
    context: Context,
    rows: impl IntoView,
    hidden: impl Fn() -> u64 + Send + 'static,
) -> impl IntoView {
    let rest = move || {
        let count = hidden();
        (count > 0).then(|| {
            let href = context.log_page(None, None);
            view! { <a class="rest" href=href>{number(count)}" more"</a> }
        })
    };
    view! {
        <ul class="cells pkgs" data-arranged="">{rows}</ul>
        {rest}
    }
}
