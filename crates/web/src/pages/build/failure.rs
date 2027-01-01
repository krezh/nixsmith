use std::collections::{BTreeSet, HashMap};

use super::context::Context;
use super::outputs::Named;
use super::texts::reason;
use crate::api::{escape, read_text};
use crate::shown_state::Look;
use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::plain_text;
use nixsmith_core::views::WorkState;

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

/// What went wrong, once for outputs that failed because of the same thing. Not for those that need
/// one of `explained`, which are outputs with a place of their own.
pub fn failures(
    context: Context,
    outputs: &[Named],
    explained: &BTreeSet<String>,
) -> impl IntoView + use<> {
    let mut causes: Vec<(&Named, Vec<&str>)> = Vec::new();
    for output in outputs.iter().filter(|output| output.look() == Look::Bad) {
        let cause = output.details.failed_derivation.as_ref();
        let is_explained = cause.is_some_and(|cause| explained.contains(cause));
        if is_explained && output.details.state == WorkState::DependencyFailed {
            continue;
        }
        let same = causes.iter_mut().find(|(first, _)| {
            cause.is_some() && first.details.failed_derivation.as_ref() == cause
        });
        match same {
            Some((_, names)) => names.push(&output.name),
            None => causes.push((output, vec![&output.name])),
        }
    }
    let causes = causes.into_iter().map(|(output, names)| {
        let details = &output.details;
        let whole_reason = details.reason.clone().unwrap_or_default();
        let log = match &details.failed_derivation {
            Some(failed) => {
                log_end(context, Some(&details.attribute), failed, whole_reason).into_any()
            }
            None => text(&whole_reason).into_any(),
        };
        view! {
            <div class="why">
                <p><b>{names.join(", ")}</b>" "{reason(details)}</p>
                {log}
            </div>
        }
    });
    causes.collect_view()
}

/// The last lines of a log, and where all of it is. `otherwise` is shown if there are none.
pub fn log_end(
    context: Context,
    output: Option<&str>,
    derivation: &str,
    otherwise: String,
) -> impl IntoView + use<> {
    let href = context.log_page(output, Some(derivation));
    let (build, started_at) = (context.build.get(), context.started_at.get());
    let end = context.log_ends.read(build, started_at, derivation);
    let end = move || {
        let end = end.get();
        text(if end.is_empty() { &otherwise } else { &end })
    };
    view! {
        {end}
        <a class="whole" href=href>"Whole log"</a>
    }
}

fn text(text: &str) -> Option<impl IntoView + use<>> {
    (!text.is_empty()).then(|| view! { <pre>{lines(text)}</pre> })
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
