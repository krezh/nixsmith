use std::ops::ControlFlow;

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::DeserializeOwned;

use crate::api::{self, Problem};
use crate::connection::{Connection, Received};

/// Something from the server. Nothing until the first answer.
pub struct Loaded<T: Send + Sync + 'static> {
    value: RwSignal<Option<Result<T, Problem>>>,
    again: Trigger,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Missing,
    Failed,
    Found,
}

impl<T: Send + Sync + 'static> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for Loaded<T> {}

impl<T: Clone + DeserializeOwned + Send + Sync + 'static> Loaded<T> {
    fn new() -> Self {
        Self {
            value: RwSignal::new(None),
            again: Trigger::new(),
        }
    }

    pub fn get(self) -> Option<Result<T, Problem>> {
        self.value.get()
    }

    /// Pages are only drawn again when this changes. What is on them follows `found`.
    pub fn phase(self) -> Memo<Phase> {
        Memo::new(move |_| {
            self.value.with(|value| match value {
                None => Phase::Loading,
                Some(Ok(_)) => Phase::Found,
                Some(Err(Problem::NotFound)) => Phase::Missing,
                Some(Err(_)) => Phase::Failed,
            })
        })
    }

    /// The newest one that was found, if there is one now.
    pub fn found(self) -> Option<Memo<T>>
    where
        T: PartialEq,
    {
        let first = self.value.get_untracked()?.ok()?;
        Some(Memo::new(move |previous: Option<&T>| {
            let found = self.value.get().and_then(Result::ok);
            found.or(previous.cloned()).unwrap_or(first.clone())
        }))
    }

    pub fn try_again(self) {
        self.value.set(None);
        self.again.notify();
    }

    fn is_gone(self) -> bool {
        let value = self.value.try_get_untracked().flatten();
        matches!(value, Some(Err(Problem::NotFound)))
    }

    fn read(self, path: String) {
        spawn_local(async move {
            let found = api::read(&path).await;
            // The page may be gone by now.
            self.value.try_set(Some(found));
        });
    }

    /// Finds out why a connection was lost. What is shown stays, unless it is really gone.
    fn check(self, path: String) {
        spawn_local(async move {
            let found: Result<T, Problem> = api::read(&path).await;
            let is_shown = matches!(self.value.try_get_untracked(), Some(Some(Ok(_))));
            if !is_shown || matches!(found, Ok(_) | Err(Problem::NotFound)) {
                self.value.try_set(Some(found));
            }
        });
    }
}

/// Reads it once.
pub fn once<T>(path: &'static str) -> Loaded<T>
where
    T: Clone + DeserializeOwned + Send + Sync + 'static,
{
    let loaded = Loaded::new();
    Effect::new(move |_| {
        loaded.again.track();
        loaded.read(path.into());
    });
    loaded
}

/// Follows it. `path` gives the address and the query, if there is one.
pub fn live<T>(path: impl Fn() -> (String, String) + Send + Sync + 'static) -> Loaded<T>
where
    T: Clone + DeserializeOwned + Send + Sync + 'static,
{
    let loaded = Loaded::new();
    let path = Memo::new(move |_| path());
    Effect::new(move |previous: Option<Connection>| {
        drop(previous);
        loaded.again.track();
        let (path, query) = path.get();
        let events = api::url(&format!("{path}/events{query}"));
        let plain = format!("{path}{query}");
        Connection::open(events, &["page"], move |received| {
            match received {
                Received::Event(_, text) => {
                    let found = serde_json::from_str(&text).map_err(|_| Problem::NoAnswer);
                    loaded.value.try_set(Some(found));
                }
                Received::Lost => loaded.check(plain.clone()),
                Received::Retry if loaded.is_gone() => return ControlFlow::Break(()),
                Received::Open | Received::Retry => {}
            }
            ControlFlow::Continue(())
        })
    });
    loaded
}
