use crate::TrustLevel;

/// The name of a cache defined by the admin.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheName(pub String);

/// Identifies one pull request across all git hosts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PullRequestId {
    pub git_host: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

/// Where the code behind a build comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BuildOrigin {
    Trusted,
    UntrustedPullRequest(PullRequestId),
}

/// Decides which builds may share work and results.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResultScope {
    pub cache: CacheName,
    pub origin: BuildOrigin,
}

impl ResultScope {
    /// Trusted builds share within a cache. An untrusted pull request shares only with itself.
    pub fn shares_with(&self, other: &Self) -> bool {
        self == other
    }

    pub fn trust(&self) -> TrustLevel {
        match self.origin {
            BuildOrigin::Trusted => TrustLevel::Trusted,
            BuildOrigin::UntrustedPullRequest(_) => TrustLevel::Untrusted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trusted(cache: &str) -> ResultScope {
        ResultScope {
            cache: CacheName(cache.into()),
            origin: BuildOrigin::Trusted,
        }
    }

    fn untrusted(cache: &str, repo: &str, number: u64) -> ResultScope {
        ResultScope {
            cache: CacheName(cache.into()),
            origin: BuildOrigin::UntrustedPullRequest(PullRequestId {
                git_host: "github".into(),
                owner: "owner".into(),
                repo: repo.into(),
                number,
            }),
        }
    }

    #[test]
    fn trusted_builds_share_within_a_cache() {
        assert!(trusted("main").shares_with(&trusted("main")));
        assert!(!trusted("main").shares_with(&trusted("other")));
    }

    #[test]
    fn untrusted_and_trusted_never_share() {
        let pull_request = untrusted("main", "repo", 1);
        assert!(!trusted("main").shares_with(&pull_request));
        assert!(!pull_request.shares_with(&trusted("main")));
    }

    #[test]
    fn untrusted_pull_request_shares_only_with_itself() {
        let pull_request = untrusted("main", "repo", 1);
        assert!(pull_request.shares_with(&untrusted("main", "repo", 1)));
        assert!(!pull_request.shares_with(&untrusted("main", "repo", 2)));
        assert!(!pull_request.shares_with(&untrusted("main", "other", 1)));
        assert!(!pull_request.shares_with(&untrusted("other", "repo", 1)));
    }

    #[test]
    fn trust_follows_the_origin() {
        assert_eq!(trusted("main").trust(), TrustLevel::Trusted);
        assert_eq!(untrusted("main", "repo", 1).trust(), TrustLevel::Untrusted);
    }
}
