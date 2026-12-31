use std::collections::HashMap;
use std::sync::Arc;

use kube::ResourceExt;
use nixsmith_core::{CacheName, CacheSettings, RepoSettings};

use crate::{BuilderPolicy, Cache, GitHost, NewCondition, Repository};

/// Every resource as it is in the cluster.
#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub git_hosts: Vec<Arc<GitHost>>,
    pub caches: Vec<Arc<Cache>>,
    pub repositories: Vec<Arc<Repository>>,
    pub builder_policies: Vec<Arc<BuilderPolicy>>,
}

/// What Nixsmith works with, and what to tell the admin about each repository.
#[derive(Debug, Default)]
pub struct Review {
    pub caches: Vec<CacheSettings>,
    pub repos: Vec<RepoSettings>,
    pub conditions: Vec<(Arc<Repository>, Vec<NewCondition>)>,
}

/// Checks what the API server cannot: whether the resources fit together.
pub fn review(resources: &Resources) -> Review {
    let mut review = Review {
        caches: resources.caches.iter().map(|c| cache_settings(c)).collect(),
        ..Review::default()
    };

    // The oldest resource keeps a repo that several claim.
    let mut repositories = resources.repositories.clone();
    repositories.sort_by_key(|r| (r.creation_timestamp(), r.name_any()));
    let mut claimed: HashMap<(String, String, String), String> = HashMap::new();

    for repository in repositories {
        let settings = repo_settings(&repository);
        // Git hosts ignore case in names.
        let key = (
            settings.git_host.clone(),
            settings.owner.to_lowercase(),
            settings.name.to_lowercase(),
        );
        let problem = missing_reference(resources, &repository).or_else(|| {
            let first = claimed.get(&key)?;
            Some((
                "Duplicate",
                format!("Repository \"{first}\" already builds this repo"),
            ))
        });
        let mut conditions = Vec::new();
        match problem {
            Some((reason, message)) => conditions.push(NewCondition {
                type_: "Accepted",
                status: false,
                reason,
                message,
            }),
            None => {
                conditions.push(NewCondition {
                    type_: "Accepted",
                    status: true,
                    reason: "Accepted",
                    message: "Everything this resource refers to exists".into(),
                });
                conditions.push(exposure(&settings, &review.caches));
                claimed.insert(key, settings.resource_name.clone());
                review.repos.push(settings);
            }
        }
        review.conditions.push((repository, conditions));
    }
    review
}

fn cache_settings(cache: &Cache) -> CacheSettings {
    CacheSettings {
        name: CacheName(cache.name_any()),
        public: cache.spec.public,
    }
}

fn repo_settings(repository: &Repository) -> RepoSettings {
    let spec = &repository.spec;
    RepoSettings {
        resource_name: repository.name_any(),
        git_host: spec.git_host_ref.name.clone(),
        owner: spec.owner.clone(),
        name: spec.name.clone(),
        cache: CacheName(spec.cache_ref.name.clone()),
        public_read: spec.public_read,
        accept_flake_config: spec.accept_flake_config,
    }
}

fn missing_reference(
    resources: &Resources,
    repository: &Repository,
) -> Option<(&'static str, String)> {
    let spec = &repository.spec;
    let missing = |kind, name: &str| format!("{kind} \"{name}\" does not exist");
    if !contains(&resources.git_hosts, &spec.git_host_ref.name) {
        return Some((
            "GitHostNotFound",
            missing("GitHost", &spec.git_host_ref.name),
        ));
    }
    if !contains(&resources.caches, &spec.cache_ref.name) {
        return Some(("CacheNotFound", missing("Cache", &spec.cache_ref.name)));
    }
    let policy = &spec.builder_policy_ref.name;
    if !contains(&resources.builder_policies, policy) {
        return Some(("BuilderPolicyNotFound", missing("BuilderPolicy", policy)));
    }
    None
}

fn contains<K: ResourceExt>(resources: &[Arc<K>], name: &str) -> bool {
    resources
        .iter()
        .any(|r| r.meta().name.as_deref() == Some(name))
}

fn exposure(repo: &RepoSettings, caches: &[CacheSettings]) -> NewCondition {
    let public = caches.iter().any(|c| c.name == repo.cache && c.public);
    let exposed = public && !repo.public_read;
    let (reason, message) = if exposed {
        (
            "PublicCache",
            format!(
                "Cache \"{}\" is public, so anyone can download this repo's results and the sources they refer to",
                repo.cache.0
            ),
        )
    } else {
        ("NotExposed", "The cache fits the repo's visibility".into())
    };
    NewCondition {
        type_: "SourcesExposed",
        status: exposed,
        reason,
        message,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn resources(repositories: &[Repository]) -> Resources {
        let object = |kind: &str, name: &str, spec: serde_json::Value| {
            json!({
                "apiVersion": "nixsmith.dev/v1alpha1", "kind": kind,
                "metadata": {"name": name}, "spec": spec,
            })
        };
        let git_host = json!({
            "type": "forgejo", "url": "https://git", "credentialsSecretRef": {"name": "token"},
        });
        let private = json!({"signingKeySecretRef": {"name": "signing"}});
        let public = json!({"public": true, "signingKeySecretRef": {"name": "signing"}});
        Resources {
            git_hosts: vec![serde_json::from_value(object("GitHost", "git", git_host)).unwrap()],
            caches: vec![
                serde_json::from_value(object("Cache", "private", private)).unwrap(),
                serde_json::from_value(object("Cache", "public", public)).unwrap(),
            ],
            builder_policies: vec![
                serde_json::from_value(object("BuilderPolicy", "default", json!({}))).unwrap(),
            ],
            repositories: repositories.iter().cloned().map(Arc::new).collect(),
        }
    }

    fn repository(resource: &str, created: &str, cache: &str, name: &str) -> Repository {
        serde_json::from_value(json!({
            "apiVersion": "nixsmith.dev/v1alpha1", "kind": "Repository",
            "metadata": {"name": resource, "creationTimestamp": created},
            "spec": {
                "gitHostRef": {"name": "git"}, "owner": "owner", "name": name,
                "cacheRef": {"name": cache},
            },
        }))
        .unwrap()
    }

    fn condition<'a>(review: &'a Review, resource: &str, type_: &str) -> &'a NewCondition {
        let (_, conditions) = review
            .conditions
            .iter()
            .find(|(r, _)| r.name_any() == resource)
            .unwrap();
        conditions.iter().find(|c| c.type_ == type_).unwrap()
    }

    #[test]
    fn a_complete_repository_is_accepted() {
        let repo = repository("a", "2026-01-01T00:00:00Z", "private", "repo");
        let review = review(&resources(&[repo]));
        assert_eq!(review.repos.len(), 1);
        assert!(condition(&review, "a", "Accepted").status);
        assert!(!condition(&review, "a", "SourcesExposed").status);
    }

    #[test]
    fn a_missing_cache_is_named() {
        let repo = repository("a", "2026-01-01T00:00:00Z", "gone", "repo");
        let review = review(&resources(&[repo]));
        assert!(review.repos.is_empty());
        let accepted = condition(&review, "a", "Accepted");
        assert!(!accepted.status);
        assert_eq!(accepted.message, "Cache \"gone\" does not exist");
    }

    #[test]
    fn the_oldest_resource_keeps_the_repo() {
        let newer = repository("a", "2026-01-02T00:00:00Z", "private", "Repo");
        let older = repository("b", "2026-01-01T00:00:00Z", "private", "repo");
        let review = review(&resources(&[newer, older]));
        assert_eq!(review.repos.len(), 1);
        assert_eq!(review.repos[0].resource_name, "b");
        assert_eq!(condition(&review, "a", "Accepted").reason, "Duplicate");
    }

    #[test]
    fn a_private_repo_in_a_public_cache_gets_a_warning() {
        let repo = repository("a", "2026-01-01T00:00:00Z", "public", "repo");
        let review = review(&resources(&[repo]));
        assert!(condition(&review, "a", "SourcesExposed").status);
    }
}
