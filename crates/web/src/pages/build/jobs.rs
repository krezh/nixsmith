use leptos::prelude::*;

use super::cell::plain;
use super::context::Context;
use super::job::job;
use super::output_job::output_job;
use super::outputs::{Kind, Named};
use super::slots::Slots;
use crate::arrange::Arranger;
use crate::parts::each;
use crate::shown_state::Look;

#[derive(Default, PartialEq)]
struct Shown {
    busy: Vec<String>,
    rest: Vec<String>,
}

/// What is being built comes first, each with its log. What is finished moves to the others.
pub fn jobs(
    context: Context,
    arranger: Arranger,
    kind: Kind,
    outputs: Memo<Vec<Named>>,
) -> impl IntoView {
    let slots = Slots::new();
    let shown = arranger.follow(move |before: &Shown| {
        let all = outputs.read();
        let keys = all.iter().map(|o| (o.details.attribute.as_str(), o.look()));
        let busy = slots.fill(&before.busy, keys);
        let rest = all.iter().map(|output| &output.details.attribute);
        let rest = rest.filter(|key| !busy.contains(key)).cloned().collect();
        Shown { busy, rest }
    });
    let pick = move |part: fn(&Shown) -> &Vec<String>| {
        let all = outputs.read();
        let shown = shown.read();
        let keys = part(&shown).iter();
        let found = keys.filter_map(|key| all.iter().find(|o| o.details.attribute == *key));
        found.cloned().collect::<Vec<Named>>()
    };
    let key = |output: &Named| output.details.attribute.clone();
    let busy = each(
        move || pick(|shown| &shown.busy),
        key,
        move |output| job(context, arranger, Some(slots), output_job(output)),
    );
    let rest = each(
        move || pick(|shown| &shown.rest),
        key,
        move |output| {
            let was_built = Memo::new(move |_| output.read().look() == Look::Done);
            move || match was_built.get() {
                true => job(context, arranger, None, output_job(output)).into_any(),
                false => (move || plain(&output.read())).into_any(),
            }
        },
    );
    let class = match kind {
        Kind::Package => "cells pkgs",
        _ => "cells",
    };
    view! {
        <ul class="cells jobs" data-arranged="rolls">{busy}</ul>
        <ul class=class data-arranged="">{rest}</ul>
    }
}
