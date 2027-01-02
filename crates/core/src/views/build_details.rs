use serde::{Deserialize, Serialize};

use super::{BuildSummary, Warning};

/// How far an output or a derivation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    Waiting,
    Building,
    Succeeded,
    Failed,
    /// Something that it needs failed.
    DependencyFailed,
    Cancelled,
    /// No pod can build it, such as one for another system.
    Skipped,
}

impl WorkState {
    pub fn is_finished(self) -> bool {
        !matches!(self, Self::Waiting | Self::Building)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildDetails {
    pub build: BuildSummary,
    /// The newest evaluation of the flake.
    pub evaluation: Option<Period>,
    /// What the flake warned about meanwhile.
    #[serde(default)]
    pub warnings: Vec<Warning>,
    /// What several outputs need, which is built once for all of them. Without what is an output
    /// itself.
    pub shared: Progress,
    /// All of them that are being built or have failed, and some of the others. What is built next
    /// and what was built last comes first.
    #[serde(default)]
    pub shared_derivations: Vec<SharedDerivation>,
    /// Derivations that did not have to be built. Nothing until that is known.
    pub derivations_in_caches: Option<u64>,
    pub outputs: Vec<OutputDetails>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Period {
    pub started_at: Option<i64>,
    /// Nothing until all of it is finished.
    pub finished_at: Option<i64>,
}

/// How many derivations are built.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Progress {
    pub total: u64,
    pub succeeded: u64,
    pub failed: u64,
    /// The names of those that are being built now.
    pub building: Vec<String>,
    /// The last ones that were finished, and then those that are being built now.
    #[serde(default)]
    pub steps: Vec<DerivationDetails>,
    pub period: Period,
    /// The pods that work on it now, or the last one that did.
    pub pods: Vec<PodDetails>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct OutputDetails {
    /// Such as `packages.x86_64-linux.hello`.
    pub attribute: String,
    pub system: Option<String>,
    pub state: WorkState,
    pub reason: Option<String>,
    pub was_in_cache: bool,
    /// Its `.drv` file. Nothing if it could not be evaluated.
    pub derivation: Option<String>,
    /// What failed first, which can be the output itself.
    pub failed_derivation: Option<String>,
    /// Without what it shares with other outputs.
    pub progress: Progress,
    /// Only while it waits.
    #[serde(default)]
    pub waits_for: WaitsFor,
}

/// What an output shares with others, and is not there yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct WaitsFor {
    /// The first `.drv` files.
    pub first: Vec<String>,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct SharedDerivation {
    #[serde(flatten)]
    pub details: DerivationDetails,
    /// The places of those outputs in the list of all outputs.
    pub needed_by: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct PodDetails {
    /// Nothing until it is known where the pod runs.
    pub node: Option<String>,
    pub is_running: bool,
    pub started_at: i64,
    pub memory_limit: Option<u64>,
    pub memory_used: Option<u64>,
    /// How often it got more memory while it ran.
    pub memory_growths: u32,
    /// 1 for the first pod.
    pub number: u32,
    /// Why the pod before it did not finish.
    pub previous_problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct DerivationDetails {
    /// The `.drv` file, which is also the name of its log.
    pub derivation: String,
    pub name: String,
    pub state: WorkState,
    /// Where its newest pod runs, or ran.
    pub node: Option<String>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}
