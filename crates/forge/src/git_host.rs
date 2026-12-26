use std::fmt;

use futures::future::BoxFuture;
use nixsmith_core::CommitStatus;

use crate::{HostError, PullRequest, WebhookSecret};

/// What Nixsmith needs from a git host.
pub trait GitHost: Send + Sync {
    /// The address of the server, without a slash at the end.
    fn url(&self) -> &str;

    /// What users call it, such as `GitHub`.
    fn product(&self) -> &'static str;

    /// Makes sure there is exactly one webhook of Nixsmith's for the repo, or for all repos if
    /// the host works that way, and that it is as wanted. Returns its id.
    fn ensure_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        wanted: &'a WantedWebhook,
    ) -> BoxFuture<'a, Result<String, HostError>>;

    /// Does nothing if the webhook is gone.
    fn remove_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        id: &'a str,
    ) -> BoxFuture<'a, Result<(), HostError>>;

    fn heads<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<Heads, HostError>>;

    /// All that are open.
    fn pull_requests<'a>(
        &'a self,
        repo: &'a RepoRef,
    ) -> BoxFuture<'a, Result<Vec<PullRequest>, HostError>>;

    /// Nothing if it is not open.
    fn pull_request<'a>(
        &'a self,
        repo: &'a RepoRef,
        number: i64,
    ) -> BoxFuture<'a, Result<Option<PullRequest>, HostError>>;

    /// Whether a user may push to the repo. False for one that does not exist.
    fn can_write<'a>(
        &'a self,
        repo: &'a RepoRef,
        user: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>>;

    /// Whether a commit is part of a branch. Hosts also find commits that are only in a fork.
    fn is_on_branch<'a>(
        &'a self,
        repo: &'a RepoRef,
        branch: &'a str,
        commit: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>>;

    /// The commit that a branch or the id of a commit stands for.
    fn resolve<'a>(
        &'a self,
        repo: &'a RepoRef,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Commit, HostError>>;

    /// For the server's git proxy only.
    fn git_access<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<GitAccess, HostError>>;

    /// Shows a status next to a commit, also one of a pull request from a fork.
    fn set_status<'a>(
        &'a self,
        repo: &'a RepoRef,
        commit: &'a str,
        status: &'a CommitStatus,
    ) -> BoxFuture<'a, Result<(), HostError>>;

    /// Whether one webhook serves all repos.
    fn has_shared_webhook(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
}

impl RepoRef {
    /// Git hosts ignore case in names.
    pub fn is_same(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }
}

impl fmt::Display for RepoRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// How a webhook should be.
#[derive(Clone, Debug)]
pub struct WantedWebhook {
    /// Where the host sends events. No other webhook has the same address.
    pub address: String,
    pub secret: WebhookSecret,
    /// The one that was set up before.
    pub known_id: Option<String>,
    /// Whether that one has this secret already. Hosts never show the secret.
    pub has_secret: bool,
    /// Whether it also has to report pull requests.
    pub pull_requests: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heads {
    pub default_branch: String,
    pub branches: Vec<Branch>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub commit: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub message: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct GitAccess {
    /// The address that git clones.
    pub url: String,
    /// User and password.
    pub credentials: Option<(String, String)>,
}

impl fmt::Debug for GitAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GitAccess({}, credentials hidden)", self.url)
    }
}
