use std::collections::{HashMap, VecDeque};
use std::ops::ControlFlow;

use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::views::StepLines;

use crate::api::{escape, read_text, url};
use crate::connection::{Connection, Received};
use crate::log_text::log_lines;

/// Only this many lines of a log are kept. The page of the log has all of them.
pub const MOST_LINES: usize = 200;

/// The end of a log.
#[derive(Clone, Default)]
pub struct Tail {
    pub lines: VecDeque<String>,
    /// How many lines there were since it started again.
    pub count: usize,
    /// How often it started again.
    pub round: u32,
    /// Whether it was read after everything was written.
    is_complete: bool,
}

impl Tail {
    fn start(&mut self) {
        self.lines.clear();
        self.count = 0;
        self.round += 1;
        self.is_complete = false;
    }

    fn add(&mut self, text: &str) {
        for line in log_lines(text) {
            self.lines.push_back(line);
            self.count += 1;
        }
        let too_many = self.lines.len().saturating_sub(MOST_LINES);
        self.lines.drain(..too_many);
    }
}

/// The ends of the logs of one build, by name.
#[derive(Clone, Copy)]
pub struct Tails(StoredValue<HashMap<String, ArcRwSignal<Tail>>>);

impl Tails {
    pub fn new() -> Self {
        Self(StoredValue::new(HashMap::new()))
    }

    /// For another build.
    pub fn forget(self) {
        self.0.set_value(HashMap::new());
    }

    pub fn of(self, log: &str) -> ArcRwSignal<Tail> {
        if let Some(tail) = self.0.with_value(|tails| tails.get(log).cloned()) {
            return tail;
        }
        let tail = ArcRwSignal::new(Tail::default());
        self.0.update_value(|tails| {
            tails.insert(log.to_owned(), tail.clone());
        });
        tail
    }

    /// Gets the new lines of everything that is being built, in one connection, since browsers
    /// allow only a few.
    pub fn follow(self, build: Memo<i64>, is_running: Memo<bool>) {
        Effect::new(move |previous: Option<Option<Connection>>| {
            drop(previous);
            let events = url(&format!("builds/{}/logs/events", build.get()));
            is_running.get().then(|| {
                Connection::open(events, &["lines"], move |received| {
                    if let Received::Event(_, text) = received
                        && let Ok(new) = serde_json::from_str::<StepLines>(&text)
                    {
                        self.of(&new.log).update(|tail| {
                            if new.is_start {
                                tail.start();
                            }
                            tail.add(&new.text);
                        });
                    }
                    ControlFlow::Continue(())
                })
            })
        });
    }

    /// Reads the end of a log that gets no more lines. Only once.
    pub fn read(self, build: i64, log: &str) {
        let tail = self.of(log);
        if tail.with_untracked(|tail| tail.is_complete) {
            return;
        }
        let path = format!("builds/{build}/logs/{}?last={MOST_LINES}", escape(log));
        spawn_local(async move {
            if let Ok(text) = read_text(&path).await {
                let is_same = tail.with_untracked(|tail| tail.lines == log_lines(&text));
                let set = |tail: &mut Tail| {
                    if !is_same {
                        tail.start();
                        tail.add(&text);
                    }
                    tail.is_complete = true;
                };
                match is_same {
                    true => drop(tail.try_update_untracked(set)),
                    false => drop(tail.try_update(set)),
                }
            }
        });
    }
}
