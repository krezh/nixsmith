use std::collections::BTreeMap;
use std::time::Duration;

use k8s_openapi::api::core::v1::{Pod, Secret};
use k8s_openapi::jiff::Timestamp;
use kube::api::{DeleteParams, ListParams, ObjectMeta, Patch, PatchParams, PostParams};
use kube::runtime::watcher;
use kube::{Api, Client, Resource, ResourceExt};
use nixsmith_core::TrustLevel;
use serde_json::json;
use uuid::Uuid;

use crate::growth::{MAX_MEMORY, larger};
use crate::pod_spec::{CONTAINER, JOB_KEY, PodSettings, pod_spec};
use crate::watch::{ChangeStream, changes_of};

const ATTEMPT_LABEL: &str = "nixsmith.dev/attempt";
const KIND_LABEL: &str = "nixsmith.dev/kind";
/// The network policies of the chart use this.
const TRUST_LABEL: &str = "nixsmith.dev/trust";

/// How far a pod is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodPhase {
    /// Its container has not started yet.
    Waiting,
    Running,
    OutOfMemory,
    TimedOut,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundPod {
    pub phase: PodPhase,
    /// Nothing until Kubernetes chose one.
    pub node: Option<String>,
    /// How long its container has been running.
    pub running_for: Option<Duration>,
    /// Why it has not started, if Kubernetes says so.
    pub problem: Option<String>,
}

/// The pods that evaluate or build, which have a namespace of their own.
#[derive(Clone)]
pub struct WorkerPods {
    pods: Api<Pod>,
    secrets: Api<Secret>,
}

impl WorkerPods {
    pub fn new(client: &Client, namespace: &str) -> Self {
        Self {
            pods: Api::namespaced(client.clone(), namespace),
            secrets: Api::namespaced(client.clone(), namespace),
        }
    }

    /// Creates a pod, and a secret with its job that is deleted together with the pod.
    pub async fn start(
        &self,
        kind: &str,
        attempt: Uuid,
        settings: &PodSettings,
        job: String,
    ) -> Result<(), kube::Error> {
        let name = format!("{kind}-{attempt}");
        let trust = match settings.trust {
            TrustLevel::Trusted => "trusted",
            TrustLevel::Untrusted => "untrusted",
        };
        let labels = BTreeMap::from([
            (ATTEMPT_LABEL.into(), attempt.to_string()),
            (KIND_LABEL.into(), kind.into()),
            (TRUST_LABEL.into(), trust.into()),
        ]);
        let of_kind = BTreeMap::from([(KIND_LABEL.into(), kind.into())]);
        let annotations = settings.max_memory.clone();
        let annotations = annotations.map(|max| [(MAX_MEMORY.into(), max)]);
        let pod = Pod {
            metadata: ObjectMeta {
                name: Some(name.clone()),
                labels: Some(labels.clone()),
                annotations: annotations.map(BTreeMap::from_iter),
                ..ObjectMeta::default()
            },
            spec: Some(pod_spec(&name, settings, &of_kind)),
            ..Pod::default()
        };
        let pod = self.pods.create(&PostParams::default(), &pod).await?;
        let secret = Secret {
            metadata: ObjectMeta {
                name: Some(name.clone()),
                labels: Some(labels),
                owner_references: pod.owner_ref(&()).map(|owner| vec![owner]),
                ..ObjectMeta::default()
            },
            string_data: Some(BTreeMap::from([(JOB_KEY.into(), job)])),
            immutable: Some(true),
            ..Secret::default()
        };
        // Without its secret the pod never starts, so it is replaced as a lost one.
        if let Err(error) = self.secrets.create(&PostParams::default(), &secret).await {
            self.delete(&name).await?;
            return Err(error);
        }
        Ok(())
    }

    /// Watches the pods of every kind.
    pub fn changes(&self) -> ChangeStream {
        let config = watcher::Config::default().labels(KIND_LABEL);
        changes_of(self.pods.clone(), config)
    }

    /// The pods of a kind, by attempt.
    pub async fn list(&self, kind: &str) -> Result<BTreeMap<Uuid, FoundPod>, kube::Error> {
        let selected = ListParams::default().labels(&format!("{KIND_LABEL}={kind}"));
        let pods = self.pods.list(&selected).await?;
        let known = pods
            .iter()
            .filter(|pod| pod.meta().deletion_timestamp.is_none());
        Ok(known
            .filter_map(|pod| {
                let attempt = pod.labels().get(ATTEMPT_LABEL)?.parse().ok()?;
                let node = pod.spec.as_ref().and_then(|spec| spec.node_name.clone());
                let found = FoundPod {
                    phase: phase(pod),
                    node,
                    running_for: running_for(pod),
                    problem: problem(pod),
                };
                Some((attempt, found))
            })
            .collect())
    }

    /// Raises the memory limit of a running pod that has `limit` now. Returns the new one, or
    /// nothing if it cannot grow or the node has not answered yet.
    pub async fn more_memory(
        &self,
        kind: &str,
        attempt: Uuid,
        limit: u64,
    ) -> Result<Option<u64>, kube::Error> {
        let name = format!("{kind}-{attempt}");
        let Some(pod) = self.pods.get_opt(&name).await? else {
            return Ok(None);
        };
        let Some((resources, memory)) = larger(&pod, limit) else {
            return Ok(None);
        };
        let resources = json!({"limits": resources.limits, "requests": resources.requests});
        let patch = json!({"spec": {"containers": [{"name": CONTAINER, "resources": resources}]}});
        let (parameters, patch) = (PatchParams::default(), Patch::Strategic(patch));
        let pods = &self.pods;
        pods.patch_subresource("resize", &name, &parameters, &patch)
            .await?;
        Ok(Some(memory))
    }

    pub async fn stop(&self, kind: &str, attempt: Uuid) -> Result<(), kube::Error> {
        self.delete(&format!("{kind}-{attempt}")).await
    }

    async fn delete(&self, name: &str) -> Result<(), kube::Error> {
        match self.pods.delete(name, &DeleteParams::default()).await {
            Err(kube::Error::Api(response)) if response.code == 404 => Ok(()),
            result => result.map(drop),
        }
    }
}

fn phase(pod: &Pod) -> PodPhase {
    let Some(status) = &pod.status else {
        return PodPhase::Waiting;
    };
    let ended = matches!(status.phase.as_deref(), Some("Failed" | "Succeeded"));
    if ended && status.reason.as_deref() == Some("DeadlineExceeded") {
        return PodPhase::TimedOut;
    }
    let containers = status.container_statuses.iter().flatten();
    let mut states = containers.filter_map(|container| container.state.as_ref());
    match states.next() {
        Some(state) if state.running.is_some() => PodPhase::Running,
        Some(state) if state.terminated.is_some() => {
            let reason = state.terminated.as_ref().and_then(|t| t.reason.as_deref());
            if reason == Some("OOMKilled") {
                PodPhase::OutOfMemory
            } else {
                PodPhase::Ended
            }
        }
        _ if ended => PodPhase::Ended,
        _ => PodPhase::Waiting,
    }
}

fn problem(pod: &Pod) -> Option<String> {
    let status = pod.status.as_ref()?;
    let mut conditions = status.conditions.iter().flatten();
    let unscheduled = conditions.find(|c| c.type_ == "PodScheduled" && c.status == "False");
    if let Some(condition) = unscheduled {
        return condition.message.clone();
    }
    let containers = status.container_statuses.iter().flatten();
    let mut states = containers.filter_map(|container| container.state.as_ref());
    let waiting = states.next()?.waiting.as_ref()?;
    let reason = waiting.reason.clone()?;
    Some(match &waiting.message {
        Some(message) => format!("{reason}: {message}"),
        None => reason,
    })
}

fn running_for(pod: &Pod) -> Option<Duration> {
    let containers = pod.status.as_ref()?.container_statuses.iter().flatten();
    let mut states = containers.filter_map(|container| container.state.as_ref());
    let started = states.next()?.running.as_ref()?.started_at.as_ref()?;
    // Negative if the node's clock is ahead.
    let elapsed = Timestamp::now().duration_since(started.0);
    Some(Duration::try_from(elapsed).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase_of(status: serde_json::Value) -> PodPhase {
        phase(&serde_json::from_value(json!({"status": status})).unwrap())
    }

    #[test]
    fn a_pod_that_waits_says_why() {
        let problem_of =
            |status| problem(&serde_json::from_value(json!({"status": status})).unwrap());
        let full = json!({"type": "PodScheduled", "status": "False", "reason": "Unschedulable",
            "message": "0/2 nodes are available: 2 Insufficient memory."});
        assert_eq!(
            problem_of(json!({"phase": "Pending", "conditions": [full]})).as_deref(),
            Some("0/2 nodes are available: 2 Insufficient memory.")
        );
        let container = |state| json!([{"name": "x", "image": "x", "imageID": "", "ready": false, "restartCount": 0, "state": state}]);
        let no_image = json!({"reason": "ErrImagePull", "message": "not found"});
        let no_image = container(json!({"waiting": no_image}));
        assert_eq!(
            problem_of(json!({"containerStatuses": no_image})).as_deref(),
            Some("ErrImagePull: not found")
        );
        let running = container(json!({"running": {}}));
        assert_eq!(problem_of(json!({"containerStatuses": running})), None);
    }

    #[test]
    fn phases_come_from_the_container() {
        let container = |state| json!([{"name": "x", "image": "x", "imageID": "", "ready": false, "restartCount": 0, "state": state}]);
        let waiting = container(json!({"waiting": {"reason": "ContainerCreating"}}));
        assert_eq!(phase_of(json!({"phase": "Pending"})), PodPhase::Waiting);
        assert_eq!(
            phase_of(json!({"phase": "Pending", "containerStatuses": waiting})),
            PodPhase::Waiting
        );
        let running = container(json!({"running": {}}));
        assert_eq!(
            phase_of(json!({"phase": "Running", "containerStatuses": running})),
            PodPhase::Running
        );
        let killed = container(json!({"terminated": {"exitCode": 137, "reason": "OOMKilled"}}));
        assert_eq!(
            phase_of(json!({"phase": "Failed", "containerStatuses": killed})),
            PodPhase::OutOfMemory
        );
        let failed = container(json!({"terminated": {"exitCode": 1, "reason": "Error"}}));
        assert_eq!(
            phase_of(json!({"phase": "Failed", "containerStatuses": failed})),
            PodPhase::Ended
        );
        assert_eq!(
            phase_of(json!({"phase": "Failed", "reason": "DeadlineExceeded"})),
            PodPhase::TimedOut
        );
        assert_eq!(
            phase_of(json!({"phase": "Failed", "reason": "Evicted"})),
            PodPhase::Ended
        );
    }
}
