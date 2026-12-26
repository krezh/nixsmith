use std::collections::HashMap;
use std::sync::Arc;

use kube::ResourceExt;
use nixsmith_api::{ServedRepo, ServedRepos};
use nixsmith_core::{PullRequestPolicy, RepoSettings};
use nixsmith_forge::{GitHost, RepoRef};
use nixsmith_k8s::{PullRequestAuthors, PullRequests, Resources};

/// Leaves out repos that the leading replica has not saved yet.
pub fn served_repos(
    resources: &Resources,
    repos: &[RepoSettings],
    ids: &HashMap<String, i64>,
    hosts: &HashMap<String, Arc<dyn GitHost>>,
) -> ServedRepos {
    let served = repos.iter().filter_map(|repo| {
        let name = &repo.resource_name;
        let resource = resources.repositories.iter();
        let resource = resource.into_iter().find(|r| r.name_any() == *name)?;
        let host = resources.git_hosts.iter();
        let host = host.into_iter().find(|h| h.name_any() == repo.git_host)?;
        let served = ServedRepo {
            id: *ids.get(name)?,
            git_host: repo.git_host.clone(),
            host: hosts.get(&repo.git_host)?.clone(),
            repo: RepoRef {
                owner: repo.owner.clone(),
                name: repo.name.clone(),
            },
            branches: resource.spec.branches.clone(),
            pull_requests: policy(&resource.spec.pull_requests),
            webhook_rotation: host.spec.webhook_rotation,
        };
        Some((name.clone(), served))
    });
    served.collect()
}

fn policy(wanted: &PullRequests) -> PullRequestPolicy {
    PullRequestPolicy {
        enabled: wanted.enabled,
        only_team: match wanted.authors {
            PullRequestAuthors::Team => true,
            PullRequestAuthors::Anyone => false,
        },
        extra_authors: wanted.extra_authors.clone(),
        forks: wanted.forks,
    }
}
