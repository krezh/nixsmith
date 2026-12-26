use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{ResourceRequirements, Toleration};
use kube::{CustomResource, KubeSchema};
use serde::{Deserialize, Serialize};

/// How the pods that evaluate and build are set up.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize)]
#[kube(
    group = "nixsmith.dev",
    version = "v1alpha1",
    kind = "BuilderPolicy",
    plural = "builderpolicies",
    namespaced,
    category = "nixsmith",
    doc = "How the pods that evaluate and build are set up.",
    printcolumn(name = "Systems", type_ = "string", json_path = ".spec.systems"),
    printcolumn(name = "Privileged", type_ = "boolean", json_path = ".spec.privileged")
)]
#[serde(rename_all = "camelCase")]
pub struct BuilderPolicySpec {
    #[serde(default = "default_systems")]
    #[schemars(length(min = 1))]
    pub systems: Vec<String>,

    /// Nix system features that the pods offer.
    #[serde(default = "default_features")]
    pub features: Vec<String>,

    /// Runs trusted builds in privileged pods. Never applies to untrusted builds.
    #[serde(default)]
    pub privileged: bool,

    /// `Unconfined`, or the path of a profile on the nodes, relative to the kubelet's seccomp folder.
    #[serde(default = "default_seccomp_profile")]
    #[x_kube(validation = Rule::new("self != '' && !self.startsWith('/') && !self.contains('..')")
        .message("must be Unconfined, or a path relative to the kubelet's seccomp folder"))]
    #[schemars(length(max = 255))]
    pub seccomp_profile: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<PodLimits>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluator: Option<PodLimits>,

    /// Names of derivations that get a pod of their own, with or without a version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub big_derivations: Vec<String>,

    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_selector: BTreeMap<String, String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tolerations: Vec<Toleration>,
}

/// What is not set here comes from the server's configuration.
#[derive(KubeSchema, Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PodLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<ResourceRequirements>,

    /// A pod that ran out of memory is replaced by one with twice as much, up to this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[x_kube(validation = Rule::new("self.matches('^[1-9][0-9]*(Mi|Gi|Ti)$')")
        .message("must be a size in Mi, Gi or Ti, such as 16Gi"))]
    #[schemars(length(max = 16))]
    pub max_memory: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[x_kube(validation = Rule::new("self.matches('^[1-9][0-9]*[mh]$')")
        .message("must be a number of minutes or hours, such as 90m"))]
    #[schemars(length(max = 16))]
    pub timeout: Option<String>,
}

fn default_systems() -> Vec<String> {
    vec!["x86_64-linux".into()]
}

fn default_features() -> Vec<String> {
    vec!["benchmark".into(), "big-parallel".into()]
}

fn default_seccomp_profile() -> String {
    "nixsmith/builder.json".into()
}
