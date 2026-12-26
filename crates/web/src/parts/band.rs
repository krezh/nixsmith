use leptos::prelude::*;
use leptos_router::hooks::use_location;

use crate::api::escape;
use crate::viewer::use_viewer;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Repos,
    Caches,
}

/// The colored part at the top, with the navigation.
pub fn band(
    class: impl Into<Signal<&'static str>>,
    section: Section,
    head: impl IntoView,
) -> impl IntoView {
    let class = class.into();
    let on = |own| if own == section { "on" } else { "" };
    view! {
        <header id="band" class=move || format!("{} pad", class.get())>
            <nav class="in">
                <a class="logo" href="/">
                    <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true">
                        <path d="M7 2v24M7 7l12 9v10" fill="none" stroke="#fff" stroke-width="5" />
                    </svg>
                    <span>"Nixsmith"</span>
                </a>
                <a href="/" class=on(Section::Repos)>"Repos"</a>
                <a href="/caches" class=on(Section::Caches)>"Caches"</a>
                {who()}
            </nav>
            <div class="head in">{head}</div>
        </header>
    }
}

fn who() -> impl IntoView {
    let viewer = use_viewer();
    let location = use_location();
    move || {
        let me = viewer.get()?;
        let page = location.pathname.get() + &query(&location.search.get());
        Some(match me.name {
            Some(name) => {
                view! { <a class="who" href="/login" title="Log out">{name}</a> }.into_any()
            }
            None => {
                let login = format!("/login?to={}", escape(&page));
                view! { <a class="who" href=login>"Log in"</a> }.into_any()
            }
        })
    }
}

fn query(search: &str) -> String {
    match search.trim_start_matches('?') {
        "" => String::new(),
        search => format!("?{search}"),
    }
}

pub fn page(band: impl IntoView, content: impl IntoView) -> impl IntoView {
    view! {
        {band}
        <main class="pad"><div class="in">{content}</div></main>
    }
}

/// The name in the browser's tab.
pub fn set_title(title: impl Fn() -> String + 'static) {
    Effect::new(move |_| document().set_title(&format!("{} · Nixsmith", title())));
}
