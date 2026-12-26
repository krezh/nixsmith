use crate::TrustLevel;

/// Which pull requests of a repo are built, as the admin defined it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestPolicy {
    pub enabled: bool,
    /// Whether the author needs write access to the repo.
    pub only_team: bool,
    /// Treated as part of the team.
    pub extra_authors: Vec<String>,
    pub forks: bool,
}

/// What the policy alone says about a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullRequestCheck {
    Allowed(TrustLevel),
    /// Only the git host knows who is on the team.
    IfOnTeam(TrustLevel),
    Refused(&'static str),
}

/// Whether a pull request is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullRequestVerdict {
    Allowed(TrustLevel),
    /// With the reason, for people.
    Refused(String),
}

impl PullRequestPolicy {
    pub const NOT_ON_TEAM: &'static str = "The author is not part of the team";

    /// A fork is never trusted, whoever the author is, because others may push to it.
    pub fn check(&self, author: Option<&str>, is_from_fork: bool) -> PullRequestCheck {
        if !self.enabled {
            return PullRequestCheck::Refused("Pull requests are not built");
        }
        if is_from_fork && !self.forks {
            return PullRequestCheck::Refused("Pull requests from forks are not built");
        }
        let trust = if is_from_fork {
            TrustLevel::Untrusted
        } else {
            TrustLevel::Trusted
        };
        let is_extra = |author: &str| {
            let mut extra = self.extra_authors.iter();
            extra.any(|extra| extra.eq_ignore_ascii_case(author))
        };
        match author {
            _ if !self.only_team => PullRequestCheck::Allowed(trust),
            Some(author) if is_extra(author) => PullRequestCheck::Allowed(trust),
            Some(_) => PullRequestCheck::IfOnTeam(trust),
            None => PullRequestCheck::Refused(Self::NOT_ON_TEAM),
        }
    }
}

#[cfg(test)]
#[path = "pull_requests_test.rs"]
mod tests;
