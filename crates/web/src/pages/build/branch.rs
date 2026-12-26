use leptos::prelude::*;

use crate::shown_state::Look;

/// The line that leaves the trunk, and the stop at its end.
pub fn branch(look: Look) -> impl IntoView {
    const LINE: &str = "M4 0L27 23H60";
    let moving = (look == Look::Running).then(|| view! { <path class="go" d=LINE /> });
    view! {
        <span class="lead">
            <svg
                class=format!("br {}", look.class())
                viewBox="0 0 70 46"
                preserveAspectRatio="none"
                aria-hidden="true"
            >
                <path d=LINE />
                {moving}
            </svg>
            {stop(look)}
        </span>
    }
}

pub fn stop(look: Look) -> impl IntoView {
    view! { <i class=format!("stop {}", look.class())></i> }
}
