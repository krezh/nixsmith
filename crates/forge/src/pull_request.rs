use serde::Deserialize;

/// An open pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: i64,
    pub title: String,
    /// Who opened it. Nothing if the user was deleted.
    pub author: Option<String>,
    /// The newest one.
    pub commit: String,
    pub target_branch: String,
    /// Whether people without write access to the repo may have written it.
    pub is_from_fork: bool,
}

/// How every git host describes a pull request.
#[derive(Deserialize)]
pub struct HostPullRequest {
    number: i64,
    title: String,
    state: String,
    user: Option<User>,
    head: Side,
    base: Side,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Side {
    #[serde(rename = "ref")]
    reference: String,
    sha: String,
    repo: Option<Repo>,
}

#[derive(Deserialize)]
struct Repo {
    id: i64,
}

impl HostPullRequest {
    /// Nothing if it is closed, or has no commit because its contents are gone.
    pub fn open(self) -> Option<PullRequest> {
        let is_from_fork = self.is_from_fork();
        let is_open = self.state == "open" && !self.head.sha.is_empty();
        is_open.then(|| PullRequest {
            number: self.number,
            title: self.title,
            author: self.user.map(|user| user.login),
            commit: self.head.sha,
            target_branch: self.base.reference,
            is_from_fork,
        })
    }

    fn is_from_fork(&self) -> bool {
        // The repo is missing if it was deleted or is hidden.
        let is_same_repo = match (&self.head.repo, &self.base.repo) {
            (Some(head), Some(base)) => head.id == base.id,
            _ => false,
        };
        // On Forgejo and Gitea, whoever can read a repo can push a pull request right into it. It
        // is in the same repo then, but not on a branch.
        !is_same_repo || self.head.reference.starts_with("refs/")
    }
}

/// What a host says about someone's access to a repo.
#[derive(Deserialize)]
pub struct Access {
    permission: String,
}

impl Access {
    pub fn can_write(&self) -> bool {
        matches!(self.permission.as_str(), "write" | "admin" | "owner")
    }
}

#[cfg(test)]
#[path = "pull_request_test.rs"]
mod tests;
