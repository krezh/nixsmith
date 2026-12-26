use std::collections::HashMap;
use std::sync::Arc;

use kube::{Client, ResourceExt};
use nixsmith_api::{CacheNote, CacheNotes, ServedCaches};
use nixsmith_cache::ServedCache;
use nixsmith_core::CacheName;
use nixsmith_k8s::{Cache, NewCondition, set_cache_status};
use tokio::sync::watch;
use tracing::warn;

use crate::served_cache::{LoadError, load};

/// The caches whose secrets could be read, with the resource as it was then.
#[derive(Default)]
pub struct LoadedCaches(HashMap<CacheName, (Arc<Cache>, Arc<ServedCache>)>);

impl LoadedCaches {
    /// What to serve while Kubernetes does not answer, so that this does not stop downloads. The
    /// secrets are the last known ones, but who has access follows from the resource as it is
    /// now. Passwords from a secret that it does not name any more let nobody in.
    fn last_known(&self, cache: &Cache) -> Option<ServedCache> {
        let (then, served) = self.0.get(&CacheName(cache.name_any()))?;
        let (then, now) = (&then.spec, &cache.spec);
        let mut served = ServedCache::clone(served);
        served.public = now.public;
        if then.readers_secret_ref != now.readers_secret_ref {
            served.readers.clear();
        }
        if then.pushers_secret_ref != now.pushers_secret_ref {
            served.pushers.clear();
        }
        Some(served)
    }
}

/// Serves the caches as the admin defined them. Runs on every replica, since each one serves
/// them all, but only the one that leads writes the status. Returns false if Kubernetes did not
/// answer, to try it again later.
pub async fn apply(
    client: &Client,
    caches: &[Arc<Cache>],
    loaded: &mut LoadedCaches,
    served: &watch::Sender<ServedCaches>,
    notes: &watch::Sender<CacheNotes>,
    leads: bool,
) -> bool {
    let is_defined = |name: &CacheName| caches.iter().any(|cache| cache.name_any() == name.0);
    loaded.0.retain(|name, _| is_defined(name));
    let mut is_complete = true;
    let mut next = ServedCaches::new();
    let mut next_notes = CacheNotes::new();
    for cache in caches {
        let name = CacheName(cache.name_any());
        let result = load(client, cache).await;
        let problem = result.as_ref().err().map(ToString::to_string);
        next_notes.insert(name.clone(), note(cache, problem));
        if leads {
            is_complete &= write_status(client, cache, &result).await;
        }
        match result {
            Ok(ready) => {
                let ready = Arc::new(ready);
                loaded
                    .0
                    .insert(name.clone(), (cache.clone(), ready.clone()));
                next.insert(name, ready);
            }
            Err(LoadError::Settings { .. }) => {
                loaded.0.remove(&name);
            }
            Err(error) => {
                let error = &error as &dyn std::error::Error;
                warn!(error, cache = name.0, "could not load a cache, retrying");
                let last_known = loaded.last_known(cache);
                next.extend(last_known.map(|cache| (name, Arc::new(cache))));
                is_complete = false;
            }
        }
    }
    served.send_replace(next);
    notes.send_replace(next_notes);
    is_complete
}

fn note(cache: &Cache, problem: Option<String>) -> CacheNote {
    let retention = cache.spec.retention.as_ref();
    CacheNote {
        public: cache.spec.public,
        max_size: retention.and_then(|retention| retention.max_size.clone()),
        max_age: retention.and_then(|retention| retention.max_age.clone()),
        problem,
    }
}

async fn write_status(
    client: &Client,
    cache: &Cache,
    result: &Result<ServedCache, LoadError>,
) -> bool {
    let (condition, public_keys) = match result {
        Ok(served) => (
            NewCondition {
                type_: "Ready",
                status: true,
                reason: "Ready",
                message: "The cache is available".into(),
            },
            served
                .trusted_keys
                .iter()
                .map(|key| key.public().to_string())
                .collect(),
        ),
        Err(LoadError::Settings { reason, message }) => (
            NewCondition {
                type_: "Ready",
                status: false,
                reason,
                message: message.clone(),
            },
            Vec::new(),
        ),
        Err(_) => return true,
    };
    let written = set_cache_status(client, cache, &[condition], &public_keys).await;
    if let Err(error) = &written {
        let name = cache.name_any();
        warn!(%error, name, "could not write the status, retrying");
    }
    written.is_ok()
}

#[cfg(test)]
#[path = "cache_controller_test.rs"]
mod tests;
