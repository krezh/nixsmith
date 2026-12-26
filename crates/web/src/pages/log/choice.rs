use leptos::prelude::*;
use nixsmith_core::views::DerivationDetails;

use crate::parts::each;
use crate::screen::use_screen;
use crate::shown_state::{Look, Shown};

/// What failed or is being built comes first.
pub fn sort(derivations: &mut [DerivationDetails]) {
    derivations.sort_by_key(|derivation| {
        let order = match derivation.state.shown().0 {
            Look::Bad => 0,
            Look::Running => 1,
            Look::Waiting => 2,
            Look::Done => 3,
            Look::Off => 4,
        };
        (order, -derivation.finished_at.unwrap_or(0))
    });
}

/// A list next to the log, or a menu above it on small screens.
pub fn choice(
    all: impl Fn() -> Vec<DerivationDetails> + Copy + Send + Sync + 'static,
    chosen: Memo<Option<String>>,
    choose: impl Fn(String) + Clone + Send + 'static,
) -> impl IntoView {
    let is_chosen = move |path: &String| chosen.read().as_ref() == Some(path);
    let buttons = {
        let choose = choose.clone();
        move |derivation: Memo<DerivationDetails>| {
            let choose = choose.clone();
            let is_on = Memo::new(move |_| is_chosen(&derivation.read().derivation));
            let class = move || format!("dot {}", derivation.read().state.shown().0.class());
            view! {
                <li>
                    <button
                        class:on=is_on
                        aria-current=move || is_on.get().then_some("true")
                        on:click=move |_| choose(derivation.get_untracked().derivation)
                    >
                        <i class=class></i>
                        <span>{move || derivation.read().name.clone()}</span>
                    </button>
                </li>
            }
        }
    };
    let options = move |derivation: Memo<DerivationDetails>| {
        let text = move || {
            let derivation = derivation.read();
            let state = derivation.state.shown().1.to_lowercase();
            format!("{}, {state}", derivation.name)
        };
        view! {
            <option
                value=move || derivation.read().derivation.clone()
                selected=move || is_chosen(&derivation.read().derivation)
            >
                {text}
            </option>
        }
    };
    let key = |derivation: &DerivationDetails| derivation.derivation.clone();
    let list = move || view! { <ul class="drv">{each(all, key, buttons.clone())}</ul> };
    let menu = move || {
        let choose = choose.clone();
        view! {
            <select
                class="pick"
                aria-label="Derivation"
                on:change:target=move |event| choose(event.target().value())
            >
                {each(all, key, options)}
            </select>
        }
    };
    let screen = use_screen();
    // Only one of them, because a build can have tens of thousands of derivations.
    let either = move || match screen.is_narrow() {
        true => menu().into_any(),
        false => list().into_any(),
    };
    view! { <div>{either}</div> }
}
