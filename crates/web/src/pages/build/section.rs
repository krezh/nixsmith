use std::collections::BTreeSet;

use leptos::prelude::*;

use super::context::Context;
use super::failure::failures;
use super::hosts::hosts;
use super::jobs::jobs;
use super::outputs::{Kind, Named, counts, look};
use crate::arrange::Arranger;
use crate::shown_state::Look;

/// A stop with what had to be built of one kind.
pub fn section(
    context: Context,
    kind: Kind,
    outputs: Memo<Vec<Named>>,
    explained: Memo<BTreeSet<String>>,
) -> impl IntoView {
    let look = Memo::new(move |_| look(&outputs.read()));
    let counts = move || counts(&outputs.read());
    let bad = Memo::new(move |_| {
        let all = outputs.read();
        let bad = all.iter().filter(|output| output.look() == Look::Bad);
        bad.cloned().collect::<Vec<Named>>()
    });
    let arranger = Arranger::new();
    let cells = match kind {
        Kind::System => hosts(context, outputs).into_any(),
        _ => jobs(context, arranger, kind, outputs).into_any(),
    };
    view! {
        <li data-look=move || look.get().class()>
            <i class="stop"></i>
            <div class="cap"><h2>{kind.title()}</h2><p>{counts}</p></div>
            <div class="plate" node_ref=arranger.inside>
                {cells}
                {move || failures(context, &bad.read(), &explained.read())}
            </div>
        </li>
    }
}
