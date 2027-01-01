use leptos::prelude::*;

use super::context::Context;
use super::outputs::{Kind, Named};
use super::texts::{reason, state_text, version_text};
use crate::shown_state::Look;

/// A NixOS system that is not being built now.
pub fn system(context: Context, output: &Named) -> impl IntoView + use<> {
    let version = version_text(output).filter(|_| output.look() != Look::Bad);
    let about = reason(&output.details);
    let name = output.name.clone();
    let name = match output.look() == Look::Done {
        true => {
            let href = context.log_page(Some(&output.details.attribute), None);
            view! { <a href=href>{name}</a> }.into_any()
        }
        false => name.into_any(),
    };
    view! {
        <li
            class=format!("cell sys {}", output.look().class())
            title=about
            data-moves=output.details.attribute.clone()
        >
            <b>{name}</b>
            <div>
                <span>{state_text(&output.details)}</span>
                <span>{version}</span>
            </div>
        </li>
    }
}

/// Any other output that has no log to show.
pub fn plain(output: &Named) -> impl IntoView + use<> {
    let text = match output.look() {
        Look::Waiting if output.kind == Kind::Package && output.details.waits_for.total == 0 => {
            "Waiting".into()
        }
        _ => state_text(&output.details),
    };
    view! {
        <li
            class=format!("cell {}", output.look().class())
            title=reason(&output.details)
            data-moves=output.details.attribute.clone()
        >
            <div class="row"><b>{output.name.clone()}{system_name(output)}</b><span>{text}</span></div>
        </li>
    }
}

pub fn system_name(output: &Named) -> Option<impl IntoView + use<>> {
    let system = output.system.clone()?;
    Some(view! { " "<small>{system}</small> })
}
