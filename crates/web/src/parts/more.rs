use leptos::prelude::*;

use super::{chevron, fold};

/// Opens the others of one kind, if there are any.
pub fn more<V: IntoView + 'static>(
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
