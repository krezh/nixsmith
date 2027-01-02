use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildState {
    Queued,
    Evaluating,
    Building,
    Succeeded,
    Failed,
    Cancelled,
    /// Its author is not allowed to start builds.
    NotAllowed,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildSummary {
    pub id: i64,
    pub repo: String,
    pub commit: String,
    /// First line of the commit message, if it is known already.
    pub title: Option<String>,
    pub refs: Vec<BuildRef>,
    /// Who started it by hand.
    pub started_by: Option<String>,
    pub state: BuildState,
    pub reason: Option<String>,
    /// Since the last retry.
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub outputs: OutputCounts,
    /// How many different warnings its evaluation had.
    #[serde(default)]
    pub warnings: u64,
}

/// A branch or pull request that points to the build, or did.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildRef {
    pub kind: RefKind,
    pub name: String,
    /// Who pushed it, or opened the pull request.
    pub author: Option<String>,
    pub is_current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Branch,
    PullRequest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct OutputCounts {
    pub total: u64,
    pub succeeded: u64,
    /// Those of `succeeded` that were in a cache already.
    pub in_cache: u64,
    /// Also counts those that need something that failed.
    pub failed: u64,
    pub skipped: u64,
}

/// Newest first.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildPage {
    pub builds: Vec<BuildSummary>,
    /// What to pass as `before` for the next page.
    pub next: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StartBuild {
    /// The name of the repo's resource.
    pub repo: String,
    /// A branch or a commit.
    pub reference: String,
}
