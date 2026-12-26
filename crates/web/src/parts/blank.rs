use leptos::prelude::*;

use super::band::{Section, band, page};
use crate::viewer::use_viewer;

/// In place of content that is not there.
pub fn blank(title: impl IntoView, text: impl IntoView, action: impl IntoView) -> impl IntoView {
    view! {
        <div class="blank">
            <h2>{title}</h2>
            <p>{text}</p>
            {action}
        </div>
    }
}

pub fn no_answer(
    title: &'static str,
    text: &'static str,
    again: impl Fn() + 'static,
) -> impl IntoView {
    let button = view! { <button class="btn" on:click=move |_| again()>"Try again"</button> };
    blank(title, text, button)
}

/// Does not say whether it exists, because that may be private.
pub fn not_found() -> impl IntoView {
    let viewer = use_viewer();
    let head = view! { <div><h1>"Not found"</h1></div> };
    let text = move || match viewer.is_anonymous() {
        true => "It does not exist, or you have to log in to see it.",
        false => "It does not exist, or was removed.",
    };
    let action = view! { <a class="btn" href="/">"See all repos"</a> };
    page(
        band("idle", Section::Repos, head),
        blank("There is nothing here", text, action),
    )
}
