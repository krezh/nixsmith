use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use nixsmith_core::views::StartBuild;

use crate::api;
use crate::parts::{Ask, Dialog};

#[component]
pub fn StartDialog(
    repo: Memo<String>,
    ask: Ask,
    /// What the field says at first.
    branch: Memo<Option<String>>,
) -> impl IntoView {
    let reference = RwSignal::new(String::new());
    Effect::new(move |_| reference.set(branch.get().unwrap_or_default()));
    let navigate = use_navigate();
    let start = move || {
        let start = StartBuild {
            repo: repo.get_untracked(),
            reference: reference.get_untracked().trim().into(),
        };
        let navigate = navigate.clone();
        let request = async move { api::start_build(&start).await };
        ask.send(request, move |build| {
            navigate(&format!("/builds/{}", build.id), Default::default());
        });
    };
    view! {
        <Dialog ask=ask title="Start a build" no="Close" yes="Start build" on_yes=start>
            <label for="reference">"Branch or commit"</label>
            <input
                id="reference"
                required
                prop:value=reference
                on:input:target=move |event| reference.set(event.target().value())
            />
        </Dialog>
    }
}
