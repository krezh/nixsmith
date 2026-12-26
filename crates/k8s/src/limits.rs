use k8s_openapi::api::core::v1::ResourceRequirements;
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;

use crate::PodLimits;
use crate::quantity::bytes;

const MEMORY: &str = "memory";
pub(crate) const MIB: u64 = 1024 * 1024;

impl PodLimits {
    /// The policy's limits go before those of the server.
    pub fn merge(policy: Option<&Self>, server: &Self) -> Self {
        let policy = policy.cloned().unwrap_or_default();
        Self {
            resources: policy.resources.or_else(|| server.resources.clone()),
            max_memory: policy.max_memory.or_else(|| server.max_memory.clone()),
            timeout: policy.timeout.or_else(|| server.timeout.clone()),
        }
    }

    /// The most memory that the pod may use, in bytes.
    pub fn memory(&self) -> Option<u64> {
        memory(self.resources.as_ref()?)
    }

    /// How far its memory may grow, in bytes.
    pub fn max_memory(&self) -> Option<u64> {
        bytes(self.max_memory.as_deref()?)
    }

    /// What to try after this was not enough.
    pub fn more_memory(&self) -> Option<u64> {
        more(self.memory()?, self.max_memory()?)
    }

    /// The same for a pod whose predecessor had this much memory. That is what the predecessor
    /// said, so it only counts between the usual limit and the maximum.
    #[must_use]
    pub fn with_memory(mut self, memory: Option<u64>) -> Self {
        if let (Some(memory), Some(usual)) = (memory, self.memory()) {
            let memory = memory.min(self.max_memory().unwrap_or(usual));
            if let Some(resources) = &mut self.resources
                && memory > usual
            {
                grow(resources, memory);
            }
        }
        self
    }
}

/// Twice as much, up to the maximum.
pub(crate) fn more(memory: u64, max: u64) -> Option<u64> {
    (memory < max).then(|| memory.saturating_mul(2).min(max))
}

pub(crate) fn memory(resources: &ResourceRequirements) -> Option<u64> {
    bytes(&resources.limits.as_ref()?.get(MEMORY)?.0)
}

pub(crate) fn request(resources: &ResourceRequirements) -> Option<u64> {
    bytes(&resources.requests.as_ref()?.get(MEMORY)?.0)
}

pub(crate) fn set_request(resources: &mut ResourceRequirements, memory: u64) {
    let requests = resources.requests.get_or_insert_default();
    requests.insert(MEMORY.into(), quantity(memory));
}

fn quantity(memory: u64) -> Quantity {
    Quantity(format!("{}Mi", memory / MIB))
}

/// Sets the memory limit. A request that was the same as the limit stays the same, because a
/// running pod may not change its quality of service. Otherwise it becomes the old limit, which
/// is known to be needed.
pub(crate) fn grow(resources: &mut ResourceRequirements, memory: u64) {
    let limits = resources.limits.get_or_insert_default();
    let new = quantity(memory);
    let old = limits.insert(MEMORY.into(), new.clone());
    let requests = resources.requests.as_mut();
    if let (Some(request), Some(old)) = (requests.and_then(|r| r.get_mut(MEMORY)), old) {
        *request = if bytes(&request.0) == bytes(&old.0) {
            new
        } else {
            old
        };
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GIB: u64 = 1024 * MIB;

    fn limits(max_memory: Option<&str>) -> PodLimits {
        let resources = json!({"limits": {"cpu": "4", "memory": "6Gi"}});
        serde_json::from_value(json!({"resources": resources, "maxMemory": max_memory})).unwrap()
    }

    #[test]
    fn memory_doubles_up_to_the_maximum() {
        let limits = limits(Some("16Gi"));
        assert_eq!(limits.more_memory(), Some(12 * GIB));
        let limits = limits.with_memory(Some(12 * GIB));
        assert_eq!(limits.more_memory(), Some(16 * GIB));
        assert_eq!(limits.with_memory(Some(16 * GIB)).more_memory(), None);
    }

    #[test]
    fn what_a_pod_says_about_its_memory_changes_no_limit() {
        let with = |max, memory| limits(max).with_memory(Some(memory)).memory();
        assert_eq!(with(Some("16Gi"), 900 * GIB), Some(16 * GIB));
        assert_eq!(with(Some("16Gi"), GIB), Some(6 * GIB));
        // The usual limit is above the maximum.
        assert_eq!(with(Some("4Gi"), 900 * GIB), Some(6 * GIB));
    }

    #[test]
    fn without_a_maximum_memory_stays_the_same() {
        assert_eq!(limits(None).more_memory(), None);
        let limits_of_a_pod = limits(None).with_memory(Some(900 * GIB));
        assert_eq!(limits_of_a_pod.memory(), Some(6 * GIB));
        assert_eq!(limits(None).with_memory(None).memory(), Some(6 * GIB));
    }

    #[test]
    fn a_request_grows_without_changing_the_quality_of_service() {
        let request = |before: &str| {
            let resources = json!({"limits": {"memory": "4Gi"}, "requests": {"memory": before}});
            let mut resources = serde_json::from_value(resources).unwrap();
            grow(&mut resources, 8 * GIB);
            resources.requests.unwrap()[MEMORY].0.clone()
        };
        assert_eq!(request("4096Mi"), "8192Mi");
        assert_eq!(request("1Gi"), "4Gi");
    }

    #[test]
    fn the_policy_goes_before_the_server() {
        let policy = serde_json::from_value(json!({"timeout": "5h"})).unwrap();
        let merged = PodLimits::merge(Some(&policy), &limits(Some("8Gi")));
        assert_eq!(merged.timeout.as_deref(), Some("5h"));
        assert_eq!(
            (merged.memory(), merged.max_memory()),
            (Some(6 * GIB), Some(8 * GIB))
        );
    }

    #[test]
    fn half_a_gibibyte_grows_too() {
        let limits = json!({"resources": {"limits": {"memory": "1.5Gi"}}, "maxMemory": "2.5Gi"});
        let limits: PodLimits = serde_json::from_value(limits).unwrap();
        assert_eq!(limits.more_memory(), Some(5 * GIB / 2));
        let grown = limits.with_memory(Some(5 * GIB / 2)).resources.unwrap();
        assert_eq!(grown.limits.unwrap()[MEMORY].0, "2560Mi");
    }
}
