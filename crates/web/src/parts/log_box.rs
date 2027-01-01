use leptos::html;
use leptos::prelude::*;
use web_sys::{Element, HtmlElement};

use crate::size::on_resize;
use crate::tails::{MOST_LINES, Tail};

/// How far from the end someone has to be to count as reading.
const AWAY: i32 = 40;

/// The end of a log. It follows new lines, unless someone has scrolled up.
#[component]
pub fn LogBox(
    tail: ArcRwSignal<Tail>,
    /// Of what it is the log.
    #[prop(into)]
    name: String,
    /// Where the whole log is.
    href: String,
    /// What to say while there are no lines.
    #[prop(into)]
    nothing: Signal<&'static str>,
    /// Whether someone has scrolled up.
    is_read: RwSignal<bool>,
) -> impl IntoView {
    let lines = NodeRef::<html::Div>::new();
    // Where it was scrolled to when the end was last shown.
    let at_end = StoredValue::new(0);
    let follow = move |lines: &Element| {
        lines.set_scroll_top(lines.scroll_height());
        at_end.set_value(lines.scroll_top());
    };
    // The end also moves away when the lines need more room. Only people scroll up.
    let is_away = move |lines: &Element| {
        let (top, end) = (
            lines.scroll_top(),
            lines.scroll_height() - lines.client_height(),
        );
        let is_far = top < end - AWAY;
        if !is_far {
            at_end.set_value(top);
        }
        is_far && (is_read.get_untracked() || top < at_end.get_value())
    };
    let is_empty = {
        let tail = tail.clone();
        Memo::new(move |_| tail.with(|tail| tail.lines.is_empty()))
    };
    Effect::new(move |shown: Option<(u32, usize)>| {
        let shown = shown.unwrap_or_default();
        let Some(lines) = lines.get() else {
            return shown;
        };
        // New lines can come before the browser has said that someone scrolled.
        if !is_read.get_untracked() && is_away(&lines) {
            is_read.set(true);
        }
        let now = tail.with(|tail| {
            let is_same = tail.round == shown.0;
            if !is_same {
                lines.set_inner_html("");
            }
            let before = if is_same { shown.1 } else { 0 };
            let new = (tail.count - before).min(tail.lines.len());
            add(&lines, tail.lines.iter().skip(tail.lines.len() - new));
            (tail.round, tail.count)
        });
        if !is_read.get_untracked() {
            for _ in MOST_LINES..lines.child_element_count() as usize {
                if let Some(first) = lines.first_element_child() {
                    first.remove();
                }
            }
            follow(&lines);
        }
        now
    });
    // Lines need more or less room when the width changes.
    let element = move || lines.get().map(|lines| -> Element { lines.into() });
    on_resize(element, move |lines| {
        if is_read.try_get_untracked() == Some(false) {
            follow(lines);
        }
    });
    let scrolled = move |_| {
        if let Some(lines) = lines.get_untracked() {
            let is_away = is_away(&lines);
            if is_read.get_untracked() != is_away {
                is_read.set(is_away);
            }
        }
    };
    view! {
        <div
            class="lines"
            tabindex="0"
            role="log"
            aria-label=format!("Log of {name}")
            data-nothing=move || is_empty.get().then(|| nothing.get())
            node_ref=lines
            on:scroll=scrolled
        ></div>
        <a class="whole" href=href>"Whole log"</a>
    }
}

/// Added directly, since many lines can come at once.
fn add<'a>(lines: &HtmlElement, new: impl Iterator<Item = &'a String>) {
    let document = document();
    let part = document.create_document_fragment();
    for line in new {
        if let Ok(row) = document.create_element("div") {
            row.set_text_content(Some(line));
            part.append_child(&row).ok();
        }
    }
    lines.append_child(&part).ok();
}
