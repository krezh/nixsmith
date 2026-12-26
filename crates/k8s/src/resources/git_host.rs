use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Reference;

/// A git host that Nixsmith works with.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize)]
#[kube(
    group = "nixsmith.dev",
    version = "v1alpha1",
    kind = "GitHost",
    namespaced,
    category = "nixsmith",
    doc = "A git host that Nixsmith works with.",
    printcolumn(name = "Type", type_ = "string", json_path = ".spec.type"),
    printcolumn(name = "URL", type_ = "string", json_path = ".spec.url")
)]
#[serde(rename_all = "camelCase")]
pub struct GitHostSpec {
    #[serde(rename = "type")]
    pub type_: GitHostType,

    /// Address of the git host, such as https://github.com.
    #[x_kube(validation = Rule::new("self.matches('^https?://[^/?#]+(/[^?#]*)?$')")
        .message("must be an http or https address without a query"))]
    #[schemars(length(max = 2048))]
    pub url: String,

    /// Secret with the credentials. For GitHub the keys `app-id` and `private-key`, for the others `token`.
    pub credentials_secret_ref: Reference,

    /// Raise this number to give every webhook a new secret. The old one stays valid for a day.
    #[serde(default)]
    #[schemars(range(max = 2147483647))]
    pub webhook_rotation: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GitHostType {
    Github,
    Forgejo,
    Gitea,
}
