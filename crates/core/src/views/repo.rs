use serde::{Deserialize, Serialize};

use super::{BuildState, BuildSummary};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct RepoList {
    pub repos: Vec<RepoSummary>,
    /// Only shown to who is logged in.
    pub activity: Option<Activity>,
}

/// What the whole server does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Activity {
    pub pods: u64,
    pub max_pods: u64,
    /// Builds that have a pod.
    pub running_builds: u64,
    /// Builds that wait for one.
    pub waiting_builds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct RepoSummary {
    /// The name of its resource, which is also how the API calls it.
    pub name: String,
    pub owner: String,
    pub repo: String,
    /// `GitHub` or `Forgejo`. Nothing while the server cannot use the git host.
    pub host: Option<String>,
    /// Its page on the git host.
    pub url: Option<String>,
    pub cache: String,
    pub public: bool,
    /// Nothing until the git host answered once.
    pub default_branch: Option<String>,
    /// The patterns of what is built, if not only the default branch.
    pub branches: Option<Vec<String>>,
    /// Only shown to who is logged in.
    pub problem: Option<RepoProblem>,
    pub newest: Option<BuildSummary>,
    /// Builds of the default branch, oldest first.
    pub history: Vec<BuildBar>,
}

/// Why new pushes do not arrive.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct RepoProblem {
    pub message: String,
    pub checked_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildBar {
    pub id: i64,
    pub state: BuildState,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}
