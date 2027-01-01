use std::cell::Cell;

use js_sys::{Function, Promise, Reflect};
use leptos::prelude::*;
use leptos::task::{spawn_local, tick};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::HtmlElement;

/// Elements with this attribute move to their new place. Its value says which one is which.
const MOVES: &str = "[data-moves]";
/// Browsers take a picture of each element, so many of them would be slow.
const MOST: u32 = 90;
const NAME: &str = "view-transition-name";

thread_local! {
    /// Counts the movements, because a new one ends the one before it.
    static ROUND: Cell<u32> = const { Cell::new(0) };
}

/// Changes the page, and lets what is somewhere else afterwards move there.
pub fn moving(change: impl FnOnce() + 'static) {
    let Some(start) = start_function() else {
        return change();
    };
    let round = ROUND.get().wrapping_add(1);
    ROUND.set(round);
    name(true);
    let change = Closure::once_into_js(move || -> Promise {
        change();
        future_to_promise(async {
            tick().await;
            // Some may be new elements in another list.
            name(true);
            Ok(JsValue::UNDEFINED)
        })
    });
    let Ok(transition) = start.call1(&document(), &change) else {
        return;
    };
    let finished = Reflect::get(&transition, &"finished".into());
    if let Some(finished) = finished
        .ok()
        .and_then(|found| found.dyn_into::<Promise>().ok())
    {
        spawn_local(async move {
            JsFuture::from(finished).await.ok();
            if ROUND.get() == round {
                name(false);
            }
        });
    }
}

/// Nothing if the browser cannot do it, or the reader does not want it.
fn start_function() -> Option<Function> {
    if is_calm() {
        return None;
    }
    let start = Reflect::get(&document(), &"startViewTransition".into());
    start.ok()?.dyn_into().ok()
}

/// The reader does not want anything to move, or cannot see it.
pub fn is_calm() -> bool {
    let calm = window().match_media("(prefers-reduced-motion:reduce)");
    calm.ok().flatten().is_some_and(|calm| calm.matches()) || document().hidden()
}

fn name(is_moving: bool) {
    let Ok(all) = document().query_selector_all(MOVES) else {
        return;
    };
    for index in 0..all.length() {
        let element = all.item(index).and_then(|node| node.dyn_into().ok());
        let Some(element): Option<HtmlElement> = element else {
            continue;
        };
        let key = element.get_attribute("data-moves").unwrap_or_default();
        let style = element.style();
        match is_moving && index < MOST {
            true => style.set_property(NAME, &identifier(&key)).ok(),
            false => style.remove_property(NAME).ok().map(drop),
        };
    }
}

/// Styles allow only some letters in names.
fn identifier(key: &str) -> String {
    let letter = |letter: char| match letter.is_ascii_alphanumeric() {
        true => letter.to_string(),
        false => format!("_{:x}", u32::from(letter)),
    };
    format!("m-{}", key.chars().map(letter).collect::<String>())
}
