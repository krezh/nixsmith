use std::collections::BTreeSet;

use leptos::prelude::*;

use super::cell::plain;
use super::context::Context;
use super::failure::failures;
use super::hosts::hosts;
use super::job::job;
use super::outputs::{Kind, Named, counts, look};
use crate::motion::moving;
use crate::parts::each;
use crate::shown_state::Look;

/// A stop with all outputs of one kind.
pub fn section(context: Context, kind: Kind, outputs: Memo<Vec<Named>>) -> impl IntoView {
    let look = Memo::new(move |_| look(&outputs.read()));
    // A memo, because effects can miss changes of two values when one comes from the other.
    let class = Memo::new(move |_| match look.get() {
        Look::Done
            if outputs
                .read()
                .iter()
                .all(|output| output.details.was_in_cache) =>
        {
            "hit"
        }
        look => look.class(),
    });
    let counts = move || counts(&outputs.read());
    let bad = Memo::new(move |_| {
        let all = outputs.read();
        let bad = all.iter().filter(|output| output.look() == Look::Bad);
        bad.cloned().collect::<Vec<Named>>()
    });
    let cells = match kind {
        Kind::System => hosts(context, outputs).into_any(),
        _ => jobs(context, kind, outputs).into_any(),
    };
    view! {
        <li data-look=class>
            <i class="stop"></i>
            <div class="cap"><h2>{kind.title()}</h2><p>{counts}</p></div>
            <div class="plate">{cells}{move || failures(context, &bad.read())}</div>
        </li>
    }
}

/// What is being built comes first, each with its log. What is finished moves to the others.
fn jobs(context: Context, kind: Kind, outputs: Memo<Vec<Named>>) -> impl IntoView {
    let settled = RwSignal::new(BTreeSet::<String>::new());
    let busy = Memo::new(move |previous: Option<&Vec<Named>>| {
        let previous = previous.map(Vec::as_slice).unwrap_or_default();
        let settled = settled.read();
        let was_busy = |output: &Named| {
            let attribute = &output.details.attribute;
            output.look() == Look::Done
                && !settled.contains(attribute)
                && previous.iter().any(|o| o.details.attribute == *attribute)
        };
        let all = outputs.read();
        let mut busy: Vec<Named> = all
            .iter()
            .filter(|output| output.is_running() || was_busy(output))
            .cloned()
            .collect();
        // Nobody loses what they read because something else is finished.
        let place = |output: &Named| {
            let attribute = &output.details.attribute;
            let found = previous
                .iter()
                .position(|o| o.details.attribute == *attribute);
            found.unwrap_or(usize::MAX)
        };
        busy.sort_by_key(place);
        busy
    });
    let rest = Memo::new(move |_| {
        let busy = busy.read();
        let is_busy = |output: &Named| {
            let attribute = &output.details.attribute;
            busy.iter().any(|o| o.details.attribute == *attribute)
        };
        let all = outputs.read();
        let rest = all.iter().filter(|output| !is_busy(output));
        rest.cloned().collect::<Vec<Named>>()
    });
    // Something that is built again after another try has to settle again.
    Effect::new(move |_| {
        let outputs = outputs.read();
        let running = outputs.iter().filter(|output| output.is_running());
        let again: Vec<&String> = running.map(|output| &output.details.attribute).collect();
        if settled
            .read_untracked()
            .iter()
            .any(|old| again.contains(&old))
        {
            settled.update(|settled| settled.retain(|old| !again.contains(&old)));
        }
    });
    let key = |output: &Named| output.details.attribute.clone();
    let running = move || {
        let rows = each(
            move || busy.get(),
            key,
            move |output| {
                let attribute = output.get_untracked().details.attribute;
                let settle = move || {
                    let attribute = attribute.clone();
                    moving(move || {
                        settled.try_update(|settled| settled.insert(attribute));
                    });
                };
                job(context, output, settle)
            },
        );
        view! { <ul class="cells jobs">{rows}</ul> }
    };
    let others = move || {
        let rows = each(
            move || rest.get(),
            key,
            move |output| {
                let was_built = Memo::new(move |_| {
                    let output = output.read();
                    output.look() == Look::Done && !output.details.was_in_cache
                });
                move || match was_built.get() {
                    true => job(context, output, || {}).into_any(),
                    false => (move || plain(&output.read())).into_any(),
                }
            },
        );
        let class = match kind {
            Kind::Package => "cells pkgs",
            _ => "cells",
        };
        view! { <ul class=class>{rows}</ul> }
    };
    let has_busy = Memo::new(move |_| !busy.read().is_empty());
    let has_others = Memo::new(move |_| !rest.read().is_empty());
    view! {
        {move || has_busy.get().then(running)}
        {move || has_others.get().then(others)}
    }
}
