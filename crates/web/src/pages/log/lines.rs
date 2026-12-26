use std::cell::Cell;
use std::ops::ControlFlow;

use leptos::html;
use leptos::prelude::*;
use nixsmith_core::plain_text;
use nixsmith_core::views::LogLines;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::api::url;
use crate::connection::{Connection, Received};

/// More lines than this make browsers slow. The plain text has all of them.
const MOST_LINES: u32 = 20_000;
const PHASE: &str = "Running phase: ";

/// How far the page is with a log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogState {
    Loading,
    /// Nothing has been written yet.
    Waiting,
    Lines,
    /// It ended without a single line.
    Empty,
}

/// A log that grows while it is written. `path` is its address in the API.
#[component]
pub fn Lines(path: String, state: RwSignal<LogState>) -> impl IntoView {
    let follow = RwSignal::new(true);
    let search = RwSignal::new(String::new());
    let lines = NodeRef::<html::Div>::new();
    let back_to = StoredValue::new(None);
    let plain = url(&path);
    Effect::new(move |_| {
        let lines: HtmlElement = lines.get()?.unchecked_into();
        let log = LogBox {
            lines,
            number: Cell::new(0),
            back_to,
            follow,
            search,
        };
        Some(open(&path, log, state))
    });
    let has_lines = Memo::new(move |_| state.get() == LogState::Lines);
    Effect::new(move |_| {
        let search = search.get().to_lowercase();
        if let Some(lines) = lines.get()
            && let Some(last) = mark(&lines, &search)
        {
            follow.set(false);
            lines.set_scroll_top(last.offset_top() - lines.offset_top() - 60);
        }
    });
    Effect::new(move |_| {
        if follow.get() && has_lines.get() {
            // Hidden lines cannot be scrolled, so they have to be on the screen first.
            request_animation_frame(move || {
                if let Some(Some(lines)) = lines.try_get_untracked() {
                    lines.set_scroll_top(lines.scroll_height());
                }
            });
        }
    });
    let last_top = StoredValue::new(0);
    let scrolled = move |_| {
        if let Some(lines) = lines.get_untracked() {
            let top = lines.scroll_top();
            let is_at_end = lines.scroll_height() - top - lines.client_height() < 30;
            let went_up = top < last_top.get_value();
            last_top.set_value(top);
            match follow.get_untracked() {
                true if is_at_end => {}
                true if went_up => follow.set(false),
                // The end moved, because lines turned out to be higher than expected.
                true => lines.set_scroll_top(lines.scroll_height()),
                false if is_at_end && back_to.get_value().is_none() => follow.set(true),
                false => {}
            }
        }
    };
    view! {
        <div style:display=move || if has_lines.get() { "" } else { "none" }>
            <div class="lbar">
                <input
                    type="search"
                    placeholder="Search in this log"
                    aria-label="Search in this log"
                    prop:value=search
                    on:input:target=move |event| search.set(event.target().value())
                />
                <label class="chk">
                    <input
                        type="checkbox"
                        prop:checked=follow
                        on:change:target=move |event| follow.set(event.target().checked())
                    />
                    "Follow"
                </label>
                <a class="btn line" rel="external" href=plain>"Plain text"</a>
            </div>
            <div
                id="lines"
                tabindex="0"
                role="log"
                aria-label="Build log"
                node_ref=lines
                on:scroll=scrolled
            ></div>
        </div>
    }
}

/// Lines are added directly, since there can be thousands at once.
struct LogBox {
    lines: HtmlElement,
    /// Of the last line.
    number: Cell<u32>,
    /// Where the reader was before the log was sent again.
    back_to: StoredValue<Option<i32>>,
    follow: RwSignal<bool>,
    search: RwSignal<String>,
}

fn open(path: &str, log: LogBox, state: RwSignal<LogState>) -> Connection {
    let events = url(&format!("{path}?follow=true"));
    let become_ = move |new: LogState| {
        if state.try_get_untracked().is_some_and(|old| old != new) {
            state.set(new);
        }
    };
    Connection::open(events, &["lines", "end"], move |received| {
        match received {
            Received::Open if state.try_get_untracked() == Some(LogState::Loading) => {
                become_(LogState::Waiting);
            }
            Received::Event("lines", text) => {
                if let Ok(part) = serde_json::from_str::<LogLines>(&text) {
                    if part.is_start {
                        // The log of a new pod, or this one from the start after an error.
                        log.clear();
                    }
                    become_(LogState::Lines);
                    log.add(&part.text);
                }
            }
            Received::Event(..) => {
                if state.try_get_untracked() != Some(LogState::Lines) {
                    become_(LogState::Empty);
                }
                return ControlFlow::Break(());
            }
            Received::Open | Received::Lost | Received::Retry => {}
        }
        ControlFlow::Continue(())
    })
}

impl LogBox {
    fn clear(&self) {
        if !self.follow.get_untracked() {
            self.back_to.set_value(Some(self.lines.scroll_top()));
        }
        self.lines.set_inner_html("");
        self.number.set(0);
    }

    fn add(&self, text: &str) {
        let document = document();
        let part = document.create_document_fragment();
        let search = self.search.get_untracked().to_lowercase();
        let mut next = self.number.get();
        for line in plain_text(text).lines() {
            next += 1;
            // Progress bars overwrite their line. Only the last state is worth reading.
            let line = line
                .rsplit('\r')
                .find(|part| !part.is_empty())
                .unwrap_or("");
            let (Ok(row), Ok(count), Ok(words)) = (
                document.create_element("div"),
                document.create_element("u"),
                document.create_element("span"),
            ) else {
                return;
            };
            if line.starts_with(PHASE) {
                row.set_class_name("ph");
            }
            if is_hit(line, &search) {
                row.class_list().add_1("hit").ok();
            }
            count.set_text_content(Some(&next.to_string()));
            words.set_text_content(Some(line));
            row.append_child(&count).ok();
            row.append_child(&words).ok();
            part.append_child(&row).ok();
        }
        self.number.set(next);
        self.lines.append_child(&part).ok();
        for _ in MOST_LINES..self.lines.child_element_count() {
            if let Some(first) = self.lines.first_element_child() {
                first.remove();
            }
        }
        if self.follow.get_untracked() {
            self.lines.set_scroll_top(self.lines.scroll_height());
        } else if let Some(top) = self.back_to.get_value() {
            self.lines.set_scroll_top(top);
            if self.lines.scroll_top() >= top {
                self.back_to.set_value(None);
            }
        }
    }
}

fn is_hit(line: &str, search: &str) -> bool {
    !search.is_empty() && line.to_lowercase().contains(search)
}

/// Marks every line with the text, and returns the last one.
fn mark(lines: &Element, search: &str) -> Option<HtmlElement> {
    let mut last = None;
    let mut next = lines.first_element_child();
    while let Some(row) = next {
        let words = row
            .last_element_child()
            .and_then(|words| words.text_content());
        let is_hit = is_hit(&words.unwrap_or_default(), search);
        row.class_list().toggle_with_force("hit", is_hit).ok();
        next = row.next_element_sibling();
        if is_hit {
            last = row.dyn_into().ok();
        }
    }
    last
}
