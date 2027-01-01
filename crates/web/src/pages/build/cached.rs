use leptos::prelude::*;

use super::cell::system_name;
use super::outputs::{Kind, Named};
use super::texts::version_text;
use crate::parts::{chevron, each, fold};

/// The last stop: everything that did not have to be built. A search opens it.
pub fn cached(
    outputs: Memo<Vec<Named>>,
    total: Memo<usize>,
    is_searching: Memo<bool>,
) -> impl IntoView {
    let is_open = RwSignal::new(is_searching.get_untracked());
    Effect::new(move |was: Option<bool>| {
        let now = is_searching.get();
        if was.is_some_and(|was| was != now) {
            is_open.set(now);
        }
        now
    });
    let title = move || match is_searching.get() {
        true => "Already in the cache".into(),
        false => title(outputs.read().len(), total.get()),
    };
    let list = move || {
        let rows = each(
            move || outputs.get(),
            |output| output.details.attribute.clone(),
            |output| move || row(&output.read()),
        );
        view! { <div class="plate"><ul class="cells pkgs">{rows}</ul></div> }
    };
    view! {
        <li data-look="hit">
            <i class="stop"></i>
            <div class="cached" class:open=is_open>
                <button
                    class="sh"
                    aria-expanded=move || is_open.get().to_string()
                    on:click=move |_| is_open.update(|is_open| *is_open = !*is_open)
                >
                    <b>{title}</b>
                    {chevron()}
                </button>
                {fold(move || is_open.get(), list)}
            </div>
        </li>
    }
}

fn title(cached: usize, total: usize) -> String {
    match (cached, total) {
        (1, 1) => "The only output was already in the cache".into(),
        (cached, total) if cached == total => {
            format!("All {total} outputs were already in the cache")
        }
        (1, _) => "1 more was already in the cache".into(),
        (cached, _) => format!("{cached} more were already in the cache"),
    }
}

fn row(output: &Named) -> impl IntoView + use<> {
    let kind = match output.kind {
        Kind::System => Some("system"),
        Kind::Check => Some("check"),
        Kind::Shell => Some("dev shell"),
        Kind::Package | Kind::Other => None,
    };
    let kind = kind.map(|kind| view! { " "<small>{kind}</small> });
    view! {
        <li class="cell hit">
            <div class="row">
                <b>{output.name.clone()}{kind}{system_name(output)}</b>
                <span>{version_text(output)}</span>
            </div>
        </li>
    }
}
