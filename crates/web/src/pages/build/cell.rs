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
    // What came from a cache has no log.
    let has_log = output.look() == Look::Done && !output.details.was_in_cache;
    let name = match has_log {
        true => {
            let href = context.log_page(Some(&output.details.attribute), None);
            view! { <a href=href>{name}</a> }.into_any()
        }
        false => name.into_any(),
    };
    view! {
        <li
            class=format!("cell sys {}", output.class())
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
    let version = version_text(output).filter(|_| output.kind == Kind::Package);
    let text = match output.look() {
        Look::Done => version.unwrap_or_else(|| match output.kind {
            Kind::Package => String::new(),
            _ => state_text(&output.details),
        }),
        Look::Waiting if output.kind == Kind::Package => "Waiting".into(),
        _ => state_text(&output.details),
    };
    view! {
        <li
            class=format!("cell {}", output.class())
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
