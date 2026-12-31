use nixsmith_cache::ServedCache;
use nixsmith_core::{BuildJob, EvaluationJob, LOG_LIMIT, TrustLevel};
use nixsmith_k8s::PodLimits;
use nixsmith_store::{AttemptToken, WaitingEvaluation};

use crate::input_credentials::InputCredentials;
use crate::repo_policy::RepoPolicy;

/// What an evaluator gets to do.
pub fn evaluation_job(
    server: &str,
    token: &AttemptToken,
    evaluation: &WaitingEvaluation,
    repo: RepoPolicy<'_>,
    cache: &ServedCache,
    inputs: InputCredentials,
) -> EvaluationJob {
    let is_trusted = evaluation.trust == TrustLevel::Trusted;
    let kinds = repo.repository.outputs.iter();
    EvaluationJob {
        server: server.into(),
        token: token.expose().into(),
        commit: evaluation.commit.clone(),
        kinds: kinds.map(|kind| kind.attribute().into()).collect(),
        systems: repo.systems(),
        features: repo.policy.features.clone(),
        needs_isolation: !is_trusted,
        import_from_derivation: is_trusted,
        accept_flake_config: is_trusted && repo.repository.accept_flake_config,
        cache_inputs: may_cache_inputs(cache.public, &inputs),
        log_limit: LOG_LIMIT,
        upstreams: cache.upstreams.iter().map(|u| u.url.clone()).collect(),
        public_keys: public_keys(cache, evaluation.trust),
        access_tokens: inputs.access_tokens,
        netrc: inputs.netrc,
    }
}

pub fn build_job(
    server: &str,
    token: &AttemptToken,
    trust: TrustLevel,
    repo: RepoPolicy<'_>,
    cache: &ServedCache,
    limits: &PodLimits,
) -> BuildJob {
    BuildJob {
        server: server.into(),
        token: token.expose().into(),
        needs_isolation: trust == TrustLevel::Untrusted,
        // Not only those of the repo, since a step can be shared.
        systems: repo.policy.systems.clone(),
        features: repo.policy.features.clone(),
        upstreams: cache.upstreams.iter().map(|u| u.url.clone()).collect(),
        public_keys: public_keys(cache, trust),
        max_memory: limits.max_memory().max(limits.memory()),
        log_limit: LOG_LIMIT,
    }
}

/// With credentials, any of the inputs can be private. Everyone could then download it from a
/// public cache.
fn may_cache_inputs(is_public: bool, inputs: &InputCredentials) -> bool {
    !is_public || (inputs.access_tokens.is_none() && inputs.netrc.is_none())
}

/// The keys of everything a pod may use. Untrusted results only count for untrusted pods.
fn public_keys(cache: &ServedCache, trust: TrustLevel) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for signed_as in [TrustLevel::Trusted, TrustLevel::Untrusted] {
        if signed_as == TrustLevel::Trusted || trust == TrustLevel::Untrusted {
            let signing = cache.signing_keys(signed_as).iter();
            keys.extend(signing.map(|key| key.public().to_string()));
        }
    }
    for upstream in &cache.upstreams {
        keys.extend(upstream.public_keys.iter().map(ToString::to_string));
    }
    keys
}

#[cfg(test)]
#[path = "jobs_test.rs"]
mod tests;
