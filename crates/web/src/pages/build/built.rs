use leptos::prelude::*;
use nixsmith_core::words::duration;

use super::branch::branch;
use super::track::Named;
use crate::api::escape;
use crate::parts::{each, state};
use crate::shown_state::Look;

/// The last branch, with everything that is done.
pub fn built(build: Memo<i64>, outputs: Memo<Vec<Named>>) -> impl IntoView {
    let has_some = Memo::new(move |_| !outputs.read().is_empty());
    let title = move || format!("{} built", outputs.read().len());
    let items = move || {
        each(
            move || outputs.get(),
            |output| output.details.attribute.clone(),
            move |output| move || item(build.get(), output.get()),
        )
    };
    move || {
        has_some.get().then(|| {
            view! {
                <li class="gh">
                    <i class="trunk"></i>
                    {branch(Look::Done)}
                    <span class="n">{state(Look::Done, title)}</span>
                </li>
                <li>
                    <div class="built">{items()}</div>
                </li>
            }
        })
    }
}

fn item(build: i64, output: Named) -> impl IntoView {
    let Named { details, name } = output;
    let kind = Some(name.short_kind().to_owned()).filter(|kind| !kind.is_empty());
    let kind: Vec<String> = [kind, name.system].into_iter().flatten().collect();
    let kind = (!kind.is_empty()).then(|| view! { " "<span class="soft">{kind.join(", ")}</span> });
    let period = details.progress.period;
    let time = match (period.started_at, period.finished_at) {
        _ if details.was_in_cache => "cached".into(),
        (Some(start), Some(end)) => duration(end - start),
        _ => String::new(),
    };
    let content = view! { <span>{name.name}{kind}</span><span class="soft">{time}</span> };
    // What came from a cache has no log.
    if details.was_in_cache {
        return view! { <span>{content}</span> }.into_any();
    }
    let href = format!("/builds/{build}/logs?output={}", escape(&details.attribute));
    view! { <a href=href>{content}</a> }.into_any()
}
