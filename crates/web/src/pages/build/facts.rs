use leptos::prelude::*;
use nixsmith_core::views::{OutputDetails, PodDetails};
use nixsmith_core::words::{count, duration, sentence, share, size};

use crate::clock::use_clock;
use crate::shown_state::{Look, Shown as _};

/// How an output is doing: time, pod, memory and tries.
pub fn facts(output: &OutputDetails) -> impl IntoView + use<> {
    let look = output.state.shown().0;
    let progress = &output.progress;
    let pod = progress.pods.first();
    let mut facts: Vec<(&'static str, AnyView)> = Vec::new();
    match (look, progress.period.started_at) {
        (Look::Running, Some(start)) => {
            let start = pod.map_or(start, |pod| pod.started_at);
            let length = use_clock().text(move |now| duration(now - start));
            facts.push(("Running for", length.into_any()));
        }
        (_, Some(start)) => {
            if let Some(end) = progress.period.finished_at {
                facts.push(("Ran for", duration(end - start).into_any()));
            }
        }
        _ => {}
    }
    let left = progress.total.saturating_sub(progress.succeeded);
    if look == Look::Waiting && left > 0 {
        facts.push(("Left to build", count(left, "derivation").into_any()));
    }
    let nodes: Vec<&str> = progress
        .pods
        .iter()
        .filter_map(|p| p.node.as_deref())
        .collect();
    if !nodes.is_empty() {
        facts.push(("Pod", format!("on {}", nodes.join(" and ")).into_any()));
    }
    if let Some(memory) = pod.filter(|_| look == Look::Running).and_then(memory) {
        facts.push(("Memory", memory.into_any()));
    }
    if let Some(tries) = pod.and_then(|pod| tries(pod, look)) {
        facts.push(("Tries", tries.into_any()));
    }
    let facts = facts.into_iter().map(|(name, fact)| {
        view! { <div><dt>{name}</dt><dd>{fact}</dd></div> }
    });
    view! { <dl>{facts.collect_view()}</dl> }
}

/// Such as `9.2 of 16 GB, grown twice`.
fn memory(pod: &PodDetails) -> Option<String> {
    let amount = match (pod.memory_used, pod.memory_limit) {
        (Some(used), Some(limit)) => share(used, limit),
        (Some(used), None) => size(used),
        (None, Some(limit)) => format!("up to {}", size(limit)),
        (None, None) => return None,
    };
    Some(match pod.memory_growths {
        0 => amount,
        1 => format!("{amount}, grown once"),
        2 => format!("{amount}, grown twice"),
        times => format!("{amount}, grown {times} times"),
    })
}

fn tries(pod: &PodDetails, look: Look) -> Option<String> {
    let number = match pod.number {
        0 | 1 if look == Look::Bad => {
            return Some("1, a failed build is not repeated by itself".into());
        }
        0 | 1 => return None,
        2 => "Second".into(),
        3 => "Third".into(),
        number => format!("Number {number}"),
    };
    let problem = pod.previous_problem.as_deref().map(sentence);
    Some(match problem {
        Some(problem) => format!("{number}. The one before: {problem}"),
        None => number,
    })
}
