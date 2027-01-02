use serde::{Deserialize, Serialize};

use crate::StorePath;
use crate::views::Warning;

/// What an evaluator pod gets to do. It is in the pod's secret, together with its token.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationJob {
    /// Address of the server's worker endpoints.
    pub server: String,
    pub token: String,
    pub commit: String,
    /// The flake outputs to evaluate, such as `packages`.
    pub kinds: Vec<String>,
    pub systems: Vec<String>,
    pub features: Vec<String>,
    /// Only runs once the network policy applies, for untrusted code.
    pub needs_isolation: bool,
    pub import_from_derivation: bool,
    /// Whether to use the flake's `nixConfig`.
    #[serde(default)]
    pub accept_flake_config: bool,
    /// Whether to put the flake's inputs into the cache, for later evaluations.
    #[serde(default)]
    pub cache_inputs: bool,
    /// The most bytes of a log.
    pub log_limit: u64,
    /// Upstream caches and the keys of every cache, for import from derivation.
    pub upstreams: Vec<String>,
    pub public_keys: Vec<String>,
    /// For private flake inputs, in the format of Nix's `access-tokens`.
    #[serde(default)]
    pub access_tokens: Option<String>,
    /// For private flake inputs, in the format of a netrc file.
    #[serde(default)]
    pub netrc: Option<String>,
}

/// What a builder pod gets to do. It asks the server which derivations to build.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildJob {
    /// Address of the server's worker endpoints.
    pub server: String,
    pub token: String,
    /// Only runs once the network policy applies, for untrusted code.
    pub needs_isolation: bool,
    pub systems: Vec<String>,
    pub features: Vec<String>,
    pub upstreams: Vec<String>,
    pub public_keys: Vec<String>,
    /// How many bytes of memory the pod can get while it runs.
    pub max_memory: Option<u64>,
    /// The most bytes of a log.
    pub log_limit: u64,
}

/// How much memory a builder pod has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryReport {
    /// Its limit now, in bytes.
    pub limit: u64,
    /// How many bytes are used, without what the kernel can drop.
    pub used: u64,
    /// Whether the limit will soon be too little.
    pub needs_more: bool,
}

/// Something that happened in an evaluator pod.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerEvent {
    /// The first line of the commit's message.
    CommitRead {
        title: String,
    },
    /// The flake's `nixConfig` names caches. Only sent if the job accepts it.
    CachesNamed {
        urls: Vec<String>,
        public_keys: Vec<String>,
    },
    /// What the flake warned about.
    Warned {
        warnings: Vec<Warning>,
    },
    OutputFound {
        attribute: String,
        derivation: StorePath,
    },
    OutputFailed {
        attribute: String,
        reason: String,
    },
    OutputSkipped {
        attribute: String,
        reason: String,
    },
    /// The evaluation is complete. With an error, nothing could be evaluated at all.
    Finished {
        error: Option<String>,
    },
}

/// A derivation that a builder has to build.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StepDerivation {
    pub derivation: StorePath,
    /// Derivations of the same step that have to be built before it.
    pub after: Vec<StorePath>,
    /// Every path it needs directly, sources included.
    pub inputs: Vec<StorePath>,
    pub outputs: Vec<StorePath>,
}

/// Something that happened in a builder pod.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BuilderEvent {
    Started {
        derivation: StorePath,
    },
    /// Built, and every output is uploaded.
    Succeeded {
        derivation: StorePath,
    },
    Failed {
        derivation: StorePath,
        reason: String,
    },
    /// Nothing is left to build.
    Finished,
}

/// Events in order. An empty list only shows that the pod is alive.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventBatch<E = WorkerEvent> {
    /// The number of the first event. The numbers start at 1, and have no gaps.
    pub first: u64,
    pub events: Vec<E>,
}

/// What an evaluator still has to upload so that its build can start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Needed {
    /// `.drv` files of what has to be built.
    pub derivations: Vec<StorePath>,
    /// Sources that those builds use.
    pub sources: Vec<StorePath>,
}
