use std::collections::BTreeMap;

use nixsmith_k8s::{FoundPod, PodSettings, WorkerPods};
use uuid::Uuid;

/// Where pods run. Tests have one of their own.
pub trait Pods {
    async fn list(&self, kind: &str) -> Result<BTreeMap<Uuid, FoundPod>, kube::Error>;

    async fn start(
        &self,
        kind: &str,
        attempt: Uuid,
        settings: &PodSettings,
        job: String,
    ) -> Result<(), kube::Error>;

    async fn stop(&self, kind: &str, attempt: Uuid) -> Result<(), kube::Error>;
}

impl Pods for WorkerPods {
    async fn list(&self, kind: &str) -> Result<BTreeMap<Uuid, FoundPod>, kube::Error> {
        Self::list(self, kind).await
    }

    async fn start(
        &self,
        kind: &str,
        attempt: Uuid,
        settings: &PodSettings,
        job: String,
    ) -> Result<(), kube::Error> {
        Self::start(self, kind, attempt, settings, job).await
    }

    async fn stop(&self, kind: &str, attempt: Uuid) -> Result<(), kube::Error> {
        Self::stop(self, kind, attempt).await
    }
}
