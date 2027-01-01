use leptos::prelude::*;

use super::cell::system;
use super::context::Context;
use super::host::host;
use super::outputs::Named;
use crate::motion::moving;
use crate::parts::each;

/// The NixOS systems. Those that are being built are larger, and one of them can be open.
pub fn hosts(context: Context, outputs: Memo<Vec<Named>>) -> impl IntoView {
    let split = move |is_running: bool| {
        let all = outputs.read();
        let wanted = all.iter().filter(|o| o.is_running() == is_running);
        wanted.cloned().collect::<Vec<Named>>()
    };
    let running = Memo::new(move |_| split(true));
    let rest = Memo::new(move |_| split(false));
    // What the user chose: an open one, or that all are closed.
    let chosen = RwSignal::new(None::<Option<String>>);
    let open = Memo::new(move |previous: Option<&Option<String>>| {
        let running = running.read();
        let is_there = |wanted: &String| running.iter().any(|o| o.details.attribute == *wanted);
        if let Some(chosen) = chosen.get()
            && chosen.as_ref().is_none_or(is_there)
        {
            return chosen;
        }
        let previous = previous.cloned().flatten().filter(is_there);
        // A single one is open from the start.
        previous.or_else(|| match running.as_slice() {
            [only] => Some(only.details.attribute.clone()),
            _ => None,
        })
    });
    let count = Memo::new(move |_| running.read().len());
    let busy = move || {
        let rows = each(
            move || running.get(),
            |output| output.details.attribute.clone(),
            move |output| {
                let attribute = output.get_untracked().details.attribute;
                let is_open = {
                    let attribute = attribute.clone();
                    Memo::new(move |_| open.read().as_ref() == Some(&attribute))
                };
                let flip = move || {
                    let next = (!is_open.get_untracked()).then(|| attribute.clone());
                    moving(move || chosen.set(Some(next)));
                };
                host(context, output, is_open, flip)
            },
        );
        view! { <ul class="cells busy">{rows}</ul> }
    };
    let others = move || {
        let rows = each(
            move || rest.get(),
            |output| output.details.attribute.clone(),
            move |output| move || system(context, &output.read()),
        );
        view! { <ul class="cells">{rows}</ul> }
    };
    let (has_busy, has_others) = (
        Memo::new(move |_| count.get() > 0),
        Memo::new(move |_| !rest.read().is_empty()),
    );
    view! {
        {move || has_busy.get().then(busy)}
        {move || has_others.get().then(others)}
    }
}
