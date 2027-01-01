use nixsmith_core::views::{PodDetails, Progress};
use nixsmith_core::words::{sentence, share, size};

/// Such as `9.2 of 16 GB on worker-1`.
pub fn place(progress: &Progress) -> String {
    let pods = progress.pods.iter().filter(|pod| pod.is_running);
    let nodes: Vec<&str> = pods.clone().filter_map(|pod| pod.node.as_deref()).collect();
    let place = (!nodes.is_empty()).then(|| format!("on {}", nodes.join(" and ")));
    let memory = pods.clone().next().and_then(memory);
    let parts: Vec<String> = [memory, place].into_iter().flatten().collect();
    parts.join(" ")
}

fn memory(pod: &PodDetails) -> Option<String> {
    match (pod.memory_used, pod.memory_limit) {
        (Some(used), Some(limit)) => Some(share(used, limit)),
        (Some(used), None) => Some(size(used)),
        (None, Some(limit)) => Some(format!("up to {}", size(limit))),
        (None, None) => None,
    }
}

/// What was not as planned: pods that were lost, and memory that was not enough.
pub fn troubles(progress: &Progress) -> Option<String> {
    let pod = progress.pods.iter().find(|pod| pod.is_running)?;
    let number = match pod.number {
        0 | 1 => None,
        2 => Some("Second pod".to_owned()),
        3 => Some("Third pod".to_owned()),
        number => Some(format!("Pod number {number}")),
    };
    let problem = pod.previous_problem.as_deref().map(sentence);
    let number = number.map(|number| match problem {
        Some(problem) => format!("{number}. The one before: {problem}"),
        None => number,
    });
    let growths = match pod.memory_growths {
        0 => None,
        1 => Some("Got more memory once".to_owned()),
        2 => Some("Got more memory twice".to_owned()),
        times => Some(format!("Got more memory {times} times")),
    };
    let parts: Vec<String> = [growths, number].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(". "))
}
