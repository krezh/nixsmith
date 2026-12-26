use leptos::prelude::*;

use crate::shown_state::Look;

/// A dot and its meaning in words.
pub fn state(look: Look, text: impl IntoView) -> impl IntoView {
    view! {
        <span class=format!("st {}", look.class())>
            <i class="dot"></i>
            {text}
        </span>
    }
}
