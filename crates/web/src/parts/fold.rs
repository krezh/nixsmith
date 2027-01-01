use leptos::prelude::*;

/// What opens below a button. It is only made when it is opened for the first time.
pub fn fold<V: IntoView + 'static>(
    is_open: impl Fn() -> bool + Send + Sync + 'static,
    content: impl Fn() -> V + Send + 'static,
) -> impl IntoView {
    let was_open = Memo::new(move |previous: Option<&bool>| {
        previous.copied().unwrap_or_default() || is_open()
    });
    view! {
        <div class="fold">
            <div>{move || was_open.get().then(&content)}</div>
        </div>
    }
}

pub fn chevron() -> impl IntoView {
    view! {
        <svg viewBox="0 0 14 14" aria-hidden="true">
            <path d="M2 4.500l5 5 5-5" />
        </svg>
    }
}
