use kube::ResourceExt;
use nixsmith_k8s::{BuilderPolicySpec, RepositorySpec, Resources};

/// A Repository resource with the policy it refers to.
#[derive(Clone, Copy)]
pub struct RepoPolicy<'a> {
    pub repository: &'a RepositorySpec,
    pub policy: &'a BuilderPolicySpec,
}

impl<'a> RepoPolicy<'a> {
    /// Nothing if one of them does not exist. The conditions say so.
    pub fn find(resources: &'a Resources, repo: &str) -> Option<Self> {
        let mut repositories = resources.repositories.iter();
        let repository = &repositories.find(|r| r.name_any() == repo)?.spec;
        let mut policies = resources.builder_policies.iter();
        let policy = policies.find(|p| p.name_any() == repository.builder_policy_ref.name)?;
        Some(Self {
            repository,
            policy: &policy.spec,
        })
    }

    /// The systems to build for.
    pub fn systems(&self) -> Vec<String> {
        let wanted = self.repository.systems.as_ref();
        let offered = self.policy.systems.iter();
        offered
            .filter(|system| wanted.is_none_or(|wanted| wanted.contains(system)))
            .cloned()
            .collect()
    }
}
