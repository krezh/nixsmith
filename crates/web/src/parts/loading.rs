use leptos::prelude::*;

use super::band::{Section, band, page};

pub fn loading(section: Section) -> impl IntoView {
    let head = view! {
        <div>
            <div class="sk" style="height:44px;width:min(340px,80%)"></div>
            <div class="sk" style="height:20px;width:min(480px,95%)"></div>
        </div>
    };
    let row = || view! { <div class="sk" style="height:56px"></div> };
    let rows = view! {
        <div role="status" aria-label="Loading">{[(); 5].map(|()| row()).to_vec()}</div>
    };
    page(band("idle", section, head), rows)
}
