use std::collections::HashMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::plain_text;
use nixsmith_core::views::OutputDetails;

use crate::api::{escape, read_text};

const LINES: usize = 12;

/// The last lines of the logs of what failed. Each is read once, also when the page is drawn again.
/// A build that is tried again starts at another time and gets new ones.
#[derive(Clone, Copy)]
pub struct LogEnds(StoredValue<HashMap<(i64, String), ArcRwSignal<String>>>);

impl LogEnds {
    pub fn new() -> Self {
        Self(StoredValue::new(HashMap::new()))
    }

    pub fn forget(self) {
        self.0.set_value(HashMap::new());
    }

    /// What went wrong. That is the end of a log, or what Nix said if there is none.
    pub fn failure(
        self,
        build: i64,
        started_at: i64,
        output: &OutputDetails,
    ) -> impl IntoView + use<> {
        let reason = output.reason.clone().unwrap_or_default();
        let end = output.failed_derivation.as_deref();
        let end = end.map(|derivation| self.read(build, started_at, derivation));
        move || {
            let end = end.as_ref().map(|end| end.get());
            let end = end.filter(|end| !end.is_empty());
            let text = end.unwrap_or_else(|| reason.clone());
            (!text.is_empty()).then(|| view! { <pre>{lines(&text)}</pre> })
        }
    }

    fn read(self, build: i64, started_at: i64, derivation: &str) -> ArcRwSignal<String> {
        let key = (started_at, derivation.to_owned());
        if let Some(end) = self.0.with_value(|ends| ends.get(&key).cloned()) {
            return end;
        }
        let end = ArcRwSignal::new(String::new());
        self.0.update_value(|ends| {
            ends.insert(key, end.clone());
        });
        let path = format!("builds/{build}/logs/{}?last={LINES}", escape(derivation));
        let found = end.clone();
        spawn_local(async move {
            if let Ok(text) = read_text(&path).await {
                found.set(plain_text(text.trim_end()));
            }
        });
        end
    }
}

/// Differences are colored if it looks like one.
fn lines(text: &str) -> impl IntoView + use<> {
    let is_difference = text.lines().any(|line| line.starts_with("@@ "));
    let lines = text.lines().map(|line| {
        let class = match line.as_bytes().first() {
            Some(b'+') if is_difference => "add",
            Some(b'-') if is_difference => "del",
            _ => "",
        };
        view! { <span class=class>{format!("{line}\n")}</span> }
    });
    lines.collect_view()
}
