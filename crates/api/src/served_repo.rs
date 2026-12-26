use std::sync::Arc;

use nixsmith_core::{PullRequestPolicy, is_branch_wanted};
use nixsmith_forge::{GitHost, RepoRef};

/// A repo as the admin defined it, with the connection to its git host.
#[derive(Clone)]
pub struct ServedRepo {
    pub id: i64,
    /// Name of the git host's resource.
    pub git_host: String,
    pub host: Arc<dyn GitHost>,
    pub repo: RepoRef,
    /// Patterns. Without them, only the default branch is built.
    pub branches: Option<Vec<String>>,
    pub pull_requests: PullRequestPolicy,
    pub webhook_rotation: u32,
}

impl ServedRepo {
    pub fn wants(&self, default_branch: &str, branch: &str) -> bool {
        is_branch_wanted(self.branches.as_deref(), default_branch, branch)
    }
}

/// A git host with other credentials counts as another one.
impl PartialEq for ServedRepo {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.host, &other.host)
            && self.id == other.id
            && self.git_host == other.git_host
            && self.repo == other.repo
            && self.branches == other.branches
            && self.pull_requests == other.pull_requests
            && self.webhook_rotation == other.webhook_rotation
    }
}
