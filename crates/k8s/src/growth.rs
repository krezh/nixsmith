use k8s_openapi::api::core::v1::{Pod, ResourceRequirements};
use kube::ResourceExt;

use crate::limits::{MIB, grow, memory, more, request, set_request};
use crate::quantity::bytes;

pub(crate) const MAX_MEMORY: &str = "nixsmith.dev/max-memory";
/// Less than this is not worth asking for.
const SMALLEST_STEP: u64 = 128 * MIB;

/// The resources to ask for when a running pod with `limit` needs more memory, and their limit.
///
/// The first request is for twice as much. While the node has no room for a request, each further
/// one is for half of the extra memory, until it fits. Nothing if there is nothing new to ask for.
pub(crate) fn larger(pod: &Pod, limit: u64) -> Option<(ResourceRequirements, u64)> {
    let max = bytes(pod.annotations().get(MAX_MEMORY)?)?;
    let container = pod.spec.as_ref()?.containers.first()?;
    let mut resources = container.resources.clone()?;
    let asked = memory(&resources)?;
    if asked <= limit {
        let new = more(asked, max)?;
        grow(&mut resources, new);
        return Some((resources, new));
    }
    if !is_on_hold(pod) {
        return None;
    }
    if request(&resources) == Some(asked) {
        let extra = (asked - limit) / 2;
        if extra < SMALLEST_STEP {
            return None;
        }
        let new = limit + extra;
        grow(&mut resources, new);
        return Some((resources, new));
    }
    // Nodes only need room for the request, so the limit can grow without it.
    let granted = pod.status.as_ref()?.container_statuses.as_ref()?.first()?;
    let granted = request(granted.resources.as_ref()?)?;
    if request(&resources)? <= granted {
        return None;
    }
    set_request(&mut resources, granted);
    Some((resources, asked))
}

/// If the node looked at the newest request and has no room for it.
fn is_on_hold(pod: &Pod) -> bool {
    let conditions = pod.status.iter().flat_map(|status| &status.conditions);
    conditions.flatten().any(|condition| {
        condition.type_ == "PodResizePending"
            && condition.status == "True"
            && condition.observed_generation == pod.metadata.generation
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const GIB: u64 = 1024 * MIB;

    fn pod(limit: &str, request: &str, granted_request: &str, seen: Option<i64>) -> Pod {
        let resources =
            |request: &str| json!({"limits": {"memory": limit}, "requests": {"memory": request}});
        let status = json!({"name": "worker", "image": "", "imageID": "", "ready": true,
            "restartCount": 0, "resources": resources(granted_request)});
        let condition = |seen| {
            json!({"type": "PodResizePending", "status": "True",
            "reason": "Deferred", "observedGeneration": seen})
        };
        let conditions: Vec<Value> = seen.map(condition).into_iter().collect();
        serde_json::from_value(json!({
            "metadata": {"generation": 2, "annotations": {MAX_MEMORY: "14Gi"}},
            "spec": {"containers": [{"name": "worker", "resources": resources(request)}]},
            "status": {"containerStatuses": [status], "conditions": conditions}
        }))
        .unwrap()
    }

    fn asks_for(pod: &Pod, limit: u64) -> Option<(u64, u64)> {
        let (resources, new) = larger(pod, limit)?;
        assert_eq!(memory(&resources), Some(new));
        Some((new, request(&resources).unwrap()))
    }

    #[test]
    fn memory_doubles_up_to_the_maximum() {
        let grown = asks_for(&pod("4Gi", "4Gi", "4Gi", None), 4 * GIB);
        assert_eq!(grown, Some((8 * GIB, 8 * GIB)));
        let grown = asks_for(&pod("8Gi", "8Gi", "8Gi", None), 8 * GIB);
        assert_eq!(grown, Some((14 * GIB, 14 * GIB)));
        assert_eq!(asks_for(&pod("14Gi", "14Gi", "14Gi", None), 14 * GIB), None);
    }

    #[test]
    fn a_request_that_the_node_has_not_answered_stays() {
        assert_eq!(asks_for(&pod("8Gi", "8Gi", "4Gi", None), 4 * GIB), None);
        // The answer is about the request before this one.
        assert_eq!(asks_for(&pod("8Gi", "8Gi", "4Gi", Some(1)), 4 * GIB), None);
    }

    #[test]
    fn on_a_full_node_the_extra_memory_is_halved_until_it_is_too_little() {
        let mut limit = "8Gi".to_owned();
        let mut asked = Vec::new();
        while let Some((new, _)) = asks_for(&pod(&limit, &limit, "4Gi", Some(2)), 4 * GIB) {
            asked.push(new / MIB - 4096);
            limit = format!("{}Mi", new / MIB);
        }
        assert_eq!(asked, [2048, 1024, 512, 256, 128]);
    }

    #[test]
    fn on_a_full_node_a_lower_request_stays_and_the_limit_grows() {
        let grown = asks_for(&pod("8Gi", "4Gi", "1Gi", Some(2)), 4 * GIB);
        assert_eq!(grown, Some((8 * GIB, GIB)));
        assert_eq!(asks_for(&pod("8Gi", "1Gi", "1Gi", Some(2)), 4 * GIB), None);
    }
}
