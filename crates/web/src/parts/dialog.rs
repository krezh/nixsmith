use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::Problem;

/// A question that stays open until it is answered.
#[derive(Clone, Copy)]
pub struct Ask {
    is_open: RwSignal<bool>,
    is_busy: RwSignal<bool>,
    problem: RwSignal<Option<String>>,
}

impl Ask {
    pub fn new() -> Self {
        Self {
            is_open: RwSignal::new(false),
            is_busy: RwSignal::new(false),
            problem: RwSignal::new(None),
        }
    }

    pub fn open(self) {
        self.problem.set(None);
        self.is_open.set(true);
    }

    /// Closes when the server agrees, and shows its reason if not.
    pub fn send<T: 'static>(
        self,
        request: impl Future<Output = Result<T, Problem>> + 'static,
        then: impl FnOnce(T) + 'static,
    ) {
        if self.is_busy.get_untracked() {
            return;
        }
        self.is_busy.set(true);
        self.problem.set(None);
        spawn_local(async move {
            let answer = request.await;
            self.is_busy.try_set(false);
            match answer {
                Ok(answer) => {
                    self.is_open.try_set(false);
                    then(answer);
                }
                Err(problem) => drop(self.problem.try_set(Some(problem.text()))),
            }
        });
    }
}

#[component]
pub fn Dialog(
    ask: Ask,
    title: &'static str,
    no: &'static str,
    yes: &'static str,
    on_yes: impl Fn() + 'static,
    children: Children,
) -> impl IntoView {
    let dialog = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        let Some(dialog) = dialog.get() else {
            return;
        };
        match ask.is_open.get() {
            true if !dialog.open() => drop(dialog.show_modal()),
            true => {}
            false => dialog.close(),
        }
    });
    let send = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        on_yes();
    };
    let problem = move || {
        let problem = ask.problem.get()?;
        Some(view! { <p class="bad" role="alert">{problem}</p> })
    };
    view! {
        <dialog node_ref=dialog on:close=move |_| ask.is_open.set(false)>
            <form on:submit=send>
                <h2>{title}</h2>
                {children()}
                {problem}
                <div class="acts">
                    <button type="button" class="btn line" on:click=move |_| ask.is_open.set(false)>
                        {no}
                    </button>
                    <button class="btn" disabled=move || ask.is_busy.get()>{yes}</button>
                </div>
            </form>
        </dialog>
    }
}
