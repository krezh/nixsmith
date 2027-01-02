use gloo_timers::callback::Timeout;
use leptos::prelude::*;

use super::context::Context;
use super::slots::{End, Slots};
use crate::arrange::Arranger;
use crate::parts::{LogBox, chevron, fold};
use crate::shown_state::Look;

/// How long something that is finished stays where it was, in milliseconds.
const LINGER: u32 = 1500;

/// Something that is being built, or was.
pub struct Job {
    /// Which one it is on this page.
    pub key: String,
    pub name: String,
    /// The name, with what belongs to it.
    pub title: AnyView,
    pub look: Memo<Look>,
    pub time: Memo<String>,
    /// The derivation with the log. Nothing until the first one is being built.
    pub log: Memo<Option<String>>,
    pub output: Option<String>,
}

/// A cell with a log. Those in `slots` are open, and leave when they have been finished for a
/// moment and nobody reads their log.
pub fn job(context: Context, arranger: Arranger, slots: Option<Slots>, job: Job) -> impl IntoView {
    let Job {
        key,
        name,
        title,
        look,
        time,
        log,
        output,
    } = job;
    let is_running = Memo::new(move |_| look.get() == Look::Running);
    let is_closed = slots.is_some_and(|slots| slots.is_closed(&key));
    let is_open = RwSignal::new(is_running.get_untracked() && !is_closed);
    let is_scrolled = RwSignal::new(false);
    let is_read = Memo::new(move |_| is_scrolled.get() && is_open.get());
    let has_ended = RwSignal::new(false);
    Effect::new(move |was: Option<bool>| {
        let now = is_running.get();
        if let Some(was) = was.filter(|was| *was != now) {
            has_ended.set(was);
            if now {
                arranger.change(move || is_open.set(true));
            }
        }
        now
    });
    if let Some(slots) = slots {
        let key = key.clone();
        Effect::new(move |_| {
            if !has_ended.get() {
                return;
            }
            if is_read.get() {
                return slots.end(&key, End::Read);
            }
            let key = key.clone();
            let end = move || {
                let is_read = is_read.try_get_untracked().unwrap_or(true);
                if !is_read && has_ended.try_get_untracked() == Some(true) {
                    has_ended.set(false);
                    slots.end(&key, End::Settled);
                }
            };
            Timeout::new(LINGER, end).forget();
        });
    }
    let toggle = {
        let key = key.clone();
        move |_| {
            let is_opened = !is_open.get_untracked();
            if is_opened
                && !is_running.get_untracked()
                && let Some(log) = log.get_untracked()
            {
                context.tails.read(context.build.get_untracked(), &log);
            }
            if let Some(slots) = slots {
                slots.set_open(&key, is_opened);
            }
            arranger.change(move || is_open.set(is_opened));
        }
    };
    let content = move || {
        let (name, output) = (name.clone(), output.clone());
        move || {
            let Some(log) = log.get() else {
                return view! { <p class="lines">"Downloading what it needs"</p> }.into_any();
            };
            is_scrolled.set(false);
            let nothing = move || match is_running.get() {
                true => "No output yet",
                false => "It printed nothing",
            };
            view! {
                <LogBox
                    tail=context.tails.of(&log)
                    name=name.clone()
                    href=context.log_page(output.as_deref(), Some(&log))
                    nothing=Signal::derive(nothing)
                    is_read=is_scrolled
                />
            }
            .into_any()
        }
    };
    // Both in one, because a new color would take away the other.
    let class = move || {
        let open = if is_open.get() { " open" } else { "" };
        format!("cell job {}{open}", look.get().class())
    };
    view! {
        <li
            class=class
            data-moves=key
        >
            <button class="sh" aria-expanded=move || is_open.get().to_string() on:click=toggle>
                <b>{title}</b>
                <span>{time}</span>
                {chevron()}
            </button>
            {fold(move || is_open.get(), content)}
        </li>
    }
}
