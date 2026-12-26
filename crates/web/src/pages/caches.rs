use leptos::prelude::*;
use nixsmith_core::views::{CacheDetails, PushedName};
use nixsmith_core::words::{age, ago, limit, sentence, size};

use crate::clock::use_clock;
use crate::live::{Loaded, once};
use crate::parts::{Copy, Section, band, blank, loading, no_answer, page, set_title, state};
use crate::shown_state::Look;
use crate::viewer::use_viewer;

#[component]
pub fn Caches() -> impl IntoView {
    set_title(|| "Caches".into());
    let list: Loaded<Vec<CacheDetails>> = once("caches");
    move || match list.get() {
        None => loading(Section::Caches).into_any(),
        Some(Err(_)) => {
            let title = "The caches could not be loaded";
            let again = move || list.try_again();
            let content = no_answer(title, "The server did not answer.", again);
            page(head("Not loaded"), content).into_any()
        }
        Some(Ok(caches)) if caches.is_empty() => {
            page(head("Nothing here yet"), nothing()).into_any()
        }
        Some(Ok(caches)) => {
            let problems = caches.iter().filter_map(problem).collect_view();
            let caches = caches.into_iter().map(cache).collect_view();
            let head = head("What was built, ready to download with any Nix");
            page(head, view! { {problems}{caches} }).into_any()
        }
    }
}

fn head(text: &'static str) -> impl IntoView {
    let head = view! {
        <div>
            <h1>"Caches"</h1>
            <p class="sub">{text}</p>
        </div>
    };
    band("idle", Section::Caches, head)
}

fn nothing() -> impl IntoView {
    let viewer = use_viewer();
    move || match viewer.is_anonymous() {
        true => blank(
            "No cache is public",
            "Log in to see the caches of this server.",
            (),
        ),
        false => blank(
            "No caches yet",
            "Caches are added in Kubernetes, with a Cache resource.",
            (),
        ),
    }
}

fn problem(cache: &CacheDetails) -> Option<impl IntoView + use<>> {
    let problem = sentence(cache.problem.as_deref()?);
    let end = if problem.ends_with('.') { "" } else { "." };
    Some(view! {
        <div class="note bad">
            <p><b>{cache.name.clone()}" is not served."</b>" "{problem}{end}</p>
        </div>
    })
}

fn cache(cache: CacheDetails) -> impl IntoView {
    let kind = match cache.public {
        true => "Public, readable by anyone",
        false => "Needs a password",
    };
    let amount = match cache.is_served {
        true => view! {
            <p class="big">{size(cache.size)}</p>
            <p class="soft">{limits(&cache)}</p>
        }
        .into_any(),
        false => state(Look::Bad, "Not served").into_any(),
    };
    let usage = format!(
        "extra-substituters = {}\nextra-trusted-public-keys = {}",
        cache.url,
        cache.public_keys.join(" ")
    );
    view! {
        <section class="cache">
            <div>
                <h2>{cache.name.clone()}</h2>
                <p class="soft kind">{kind}</p>
                {amount}
            </div>
            <div>
                <h2 class="part">"Use it"</h2>
                <Copy text=usage />
                <h2 class="part">"Pushed by hand"</h2>
                {pushed(cache.name, cache.pushed)}
            </div>
        </section>
    }
}

/// Such as `of 500 GB. Unused results go after 30 days`.
fn limits(cache: &CacheDetails) -> String {
    let unused = cache.max_age.as_deref().map(age);
    match (cache.max_size.as_deref().map(limit), unused) {
        (Some(size), Some(age)) => format!("of {size}. Unused results go after {age}"),
        (Some(size), None) => format!("of {size}"),
        (None, Some(age)) => format!("Unused results go after {age}"),
        (None, None) => "no limit set".into(),
    }
}

fn pushed(cache: String, pushed: Vec<PushedName>) -> impl IntoView {
    if pushed.is_empty() {
        let command = format!("nixsmith push {cache} ./result");
        return view! {
            <p class="soft">"Nothing yet. Push with "<code class="mono">{command}</code></p>
        }
        .into_any();
    }
    let clock = use_clock();
    let names = pushed.into_iter().map(|push| {
        let about = clock.text(move |now| {
            let time = ago(now - push.pushed_at);
            format!("{}, by {}, {time}", size(push.size), push.pushed_by)
        });
        view! { <li><b>{push.name}</b><span class="soft">{about}</span></li> }
    });
    view! { <ul class="names">{names.collect_view()}</ul> }.into_any()
}
