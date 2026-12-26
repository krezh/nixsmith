use leptos::prelude::*;
use nixsmith_core::views::BuildState;

use crate::api;
use crate::parts::{Ask, Dialog};
use crate::viewer::use_viewer;

pub fn buttons(state: Memo<BuildState>, cancel: Ask, retry: Ask) -> impl IntoView {
    let viewer = use_viewer();
    move || {
        let button = match state.get() {
            _ if !viewer.may_act() => return None,
            BuildState::Queued | BuildState::Evaluating | BuildState::Building => view! {
                <button class="btn line" on:click=move |_| cancel.open()>"Cancel build"</button>
            }
            .into_any(),
            BuildState::Failed | BuildState::Cancelled => view! {
                <button class="btn" on:click=move |_| retry.open()>"Try again"</button>
            }
            .into_any(),
            BuildState::Succeeded | BuildState::NotAllowed => return None,
        };
        Some(view! { <div class="acts">{button}</div> })
    }
}

#[component]
pub fn CancelDialog(id: Memo<i64>, ask: Ask) -> impl IntoView {
    let cancel = move || {
        let id = id.get_untracked();
        ask.send(async move { api::act(id, "cancel").await }, |()| {});
    };
    view! {
        <Dialog
            ask=ask
            title="Cancel this build?"
            no="Keep building"
            yes="Cancel build"
            on_yes=cancel
        >
            <p>
                "Running pods stop, unless another build needs them. What is already built stays in the cache."
            </p>
        </Dialog>
    }
}

#[component]
pub fn RetryDialog(id: Memo<i64>, ask: Ask) -> impl IntoView {
    let retry = move || {
        let id = id.get_untracked();
        ask.send(async move { api::act(id, "retry").await }, |()| {});
    };
    view! {
        <Dialog ask=ask title="Try this build again?" no="Close" yes="Try again" on_yes=retry>
            <p>"What is already built is not built again."</p>
        </Dialog>
    }
}
