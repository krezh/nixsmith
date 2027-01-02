use leptos::prelude::*;
use nixsmith_core::views::Warning;
use nixsmith_core::words::{number, quotes};

use crate::parts::{each, more};

/// How many are always shown.
const SHOWN: usize = 3;

/// A stop with what the flake warned about.
pub fn warnings(all: Memo<Vec<Warning>>) -> impl IntoView {
    let count = move || format!("{} from the evaluation", number(all.read().len() as u64));
    let first = move || all.read().iter().take(SHOWN).cloned().collect();
    let rest = Memo::new(move |_| all.read().len().saturating_sub(SHOWN) as u64);
    let title = move || format!("{} more", number(rest.get()));
    let others = move || rows(move || all.read().iter().skip(SHOWN).cloned().collect());
    view! {
        <li data-look="warn">
            <i class="stop"></i>
            <div class="cap"><h2>"Warnings"</h2><p>{count}</p></div>
            <div class="plate warns">{rows(first)} {more(rest, title, others)}</div>
        </li>
    }
}

fn rows(warnings: impl Fn() -> Vec<Warning> + Send + Sync + 'static) -> impl IntoView {
    let rows = each(warnings, |warning| warning.text.clone(), row);
    view! { <ul>{rows}</ul> }
}

fn row(warning: Memo<Warning>) -> impl IntoView {
    let text = warning.get_untracked().text;
    let parts = quotes(&text).into_iter().map(|(part, is_name)| {
        let part = part.to_owned();
        match is_name {
            true => view! { <b>{part}</b> }.into_any(),
            false => part.into_any(),
        }
    });
    let times = move || {
        let times = warning.read().times;
        (times > 1).then(|| view! { <span>{number(times)}" times"</span> })
    };
    view! { <li><p>{parts.collect_view()}</p>{times}</li> }
}
