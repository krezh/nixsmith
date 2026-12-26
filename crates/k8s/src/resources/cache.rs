use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Reference;

/// A binary cache that repos can be assigned to.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize)]
#[kube(
    group = "nixsmith.dev",
    version = "v1alpha1",
    kind = "Cache",
    namespaced,
    category = "nixsmith",
    status = "CacheStatus",
    doc = "A binary cache that repos can be assigned to.",
    printcolumn(name = "Public", type_ = "boolean", json_path = ".spec.public"),
    printcolumn(
        name = "Ready",
        type_ = "string",
        json_path = ".status.conditions[?(@.type==\"Ready\")].status"
    )
)]
#[serde(rename_all = "camelCase")]
pub struct CacheSpec {
    /// Whether anyone may read the cache without a password.
    #[serde(default)]
    pub public: bool,

    /// Secret with the passwords for reading a private cache, one per key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readers_secret_ref: Option<Reference>,

    /// Secret with the push tokens for machines, one per key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushers_secret_ref: Option<Reference>,

    /// Secret with the signing keys `trusted` and `untrusted`, in the format of
    /// `nix key generate-secret`. One per line, and all of them sign.
    pub signing_key_secret_ref: Reference,

    /// Caches whose contents are used and not stored again.
    #[serde(default = "default_upstreams")]
    #[schemars(length(max = 32))]
    pub upstreams: Vec<Upstream>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
}

#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Upstream {
    #[x_kube(validation = Rule::new("self.matches('^https?://[^/?#]+(/[^?#]*)?$')")
        .message("must be an http or https address without a query"))]
    #[schemars(length(max = 2048))]
    pub url: String,

    /// Keys that sign the upstream cache's contents.
    #[schemars(length(min = 1))]
    pub public_keys: Vec<String>,
}

/// When clean-up may delete results that no branch or named push needs. Without limits, everything
/// is kept. What was used in the last two days always stays.
#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Retention {
    /// Since a result was last used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[x_kube(validation = Rule::new("self.matches('^[1-9][0-9]*[hdw]$')")
        .message("must be a number of hours, days or weeks, such as 30d"))]
    #[schemars(length(max = 16))]
    pub max_age: Option<String>,

    /// Of all files in the cache. Goes by when results were last used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[x_kube(validation = Rule::new("self.matches('^[1-9][0-9]*(Mi|Gi|Ti)$')")
        .message("must be a size in Mi, Gi or Ti, such as 500Gi"))]
    #[schemars(length(max = 16))]
    pub max_size: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CacheStatus {
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// What machines need in `trusted-public-keys` to use the cache.
    #[serde(default)]
    pub public_keys: Vec<String>,
}

fn default_upstreams() -> Vec<Upstream> {
    vec![Upstream {
        url: "https://cache.nixos.org".into(),
        public_keys: vec!["cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY=".into()],
    }]
}
