use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Reference;

/// A git repo that Nixsmith builds.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize)]
#[kube(
    group = "nixsmith.dev",
    version = "v1alpha1",
    kind = "Repository",
    plural = "repositories",
    namespaced,
    category = "nixsmith",
    status = "RepositoryStatus",
    doc = "A git repo that Nixsmith builds.",
    printcolumn(name = "Owner", type_ = "string", json_path = ".spec.owner"),
    printcolumn(name = "Repo", type_ = "string", json_path = ".spec.name"),
    printcolumn(name = "Cache", type_ = "string", json_path = ".spec.cacheRef.name"),
    printcolumn(
        name = "Accepted",
        type_ = "string",
        json_path = ".status.conditions[?(@.type==\"Accepted\")].status"
    ),
    printcolumn(
        name = "Webhook",
        type_ = "string",
        json_path = ".status.conditions[?(@.type==\"WebhookReady\")].status"
    )
)]
#[serde(rename_all = "camelCase")]
pub struct RepositorySpec {
    pub git_host_ref: Reference,

    #[x_kube(validation = Rule::new("self.matches('^[A-Za-z0-9._-]+$')")
        .message("must be the user or organisation alone, without a slash"))]
    #[schemars(length(max = 255))]
    pub owner: String,

    #[x_kube(validation = Rule::new("self.matches('^[A-Za-z0-9._-]+$')")
        .message("must be the repo's name alone, without owner or address"))]
    #[schemars(length(max = 255))]
    pub name: String,

    /// Cache that holds the results.
    pub cache_ref: Reference,

    #[serde(default = "default_builder_policy")]
    pub builder_policy_ref: Reference,

    /// Branches to build. `*` matches any text. Without a list, only the repo's default branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub branches: Option<Vec<String>>,

    #[serde(default)]
    pub pull_requests: PullRequests,

    /// Whether builds and logs are visible without login.
    #[serde(default)]
    pub public_read: bool,

    /// Kinds of flake outputs to build.
    #[serde(default = "all_output_kinds")]
    #[schemars(length(min = 1))]
    pub outputs: Vec<OutputKind>,

    /// Systems to build for. Without a list, all that the builder policy offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub systems: Option<Vec<String>>,

    /// Whether to use the caches, their keys, the experimental features and `allow-import-from-derivation` from the `nixConfig` of the flake. Only read from trusted builds. The caches that it names become upstreams of the Cache.
    #[serde(default)]
    pub accept_flake_config: bool,

    /// Secret with the keys `access-tokens` and `netrc` for private flake inputs. Only used for trusted builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_credentials_secret_ref: Option<Reference>,

    /// How many pods may run for this repo at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub max_pods: Option<u32>,
}

/// Which pull requests are built.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PullRequests {
    pub enabled: bool,
    /// `team` means people with write access to the repo.
    pub authors: PullRequestAuthors,
    /// More users to treat as part of the team, such as bots.
    pub extra_authors: Vec<String>,
    /// Whether pull requests from forks are built. They are always untrusted.
    pub forks: bool,
}

impl Default for PullRequests {
    fn default() -> Self {
        Self {
            enabled: true,
            authors: PullRequestAuthors::Team,
            extra_authors: Vec::new(),
            forks: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PullRequestAuthors {
    Team,
    Anyone,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OutputKind {
    Packages,
    Checks,
    NixosConfigurations,
    DevShells,
}

impl OutputKind {
    /// Its name in a flake.
    pub fn attribute(self) -> &'static str {
        match self {
            Self::Packages => "packages",
            Self::Checks => "checks",
            Self::NixosConfigurations => "nixosConfigurations",
            Self::DevShells => "devShells",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryStatus {
    #[serde(default)]
    pub conditions: Vec<Condition>,
}

fn default_builder_policy() -> Reference {
    Reference {
        name: "default".into(),
    }
}

fn all_output_kinds() -> Vec<OutputKind> {
    vec![
        OutputKind::Packages,
        OutputKind::Checks,
        OutputKind::NixosConfigurations,
        OutputKind::DevShells,
    ]
}
