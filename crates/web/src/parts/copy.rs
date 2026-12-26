use gloo_timers::callback::Timeout;
use leptos::prelude::*;

/// Text with a button that copies it.
#[component]
pub fn Copy(text: String) -> impl IntoView {
    let is_copied = RwSignal::new(false);
    let copied = text.clone();
    let copy = move |_| {
        drop(window().navigator().clipboard().write_text(&copied));
        is_copied.set(true);
        Timeout::new(1500, move || {
            is_copied.try_set(false);
        })
        .forget();
    };
    // Browsers only allow it on pages that were loaded safely.
    let button = window().is_secure_context().then(|| {
        let label = move || if is_copied.get() { "Copied" } else { "Copy" };
        view! { <button on:click=copy>{label}</button> }
    });
    view! { <div class="copy"><pre>{text}</pre>{button}</div> }
}
