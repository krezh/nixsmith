use nixsmith_core::{CacheSettings, RepoSettings};
use nixsmith_k8s::{Resources, Review};
use nixsmith_store::Database;
use tracing::warn;

/// The resources that the database agrees with. Builds only name their Repository, so with other
/// resources one could get the settings and the secrets of another repo.
#[derive(Default)]
pub struct SavedSettings(Option<Saved>);

struct Saved {
    caches: Vec<CacheSettings>,
    repos: Vec<RepoSettings>,
    resources: Resources,
}

impl SavedSettings {
    /// Nothing until they are saved.
    pub fn resources(&self) -> Option<&Resources> {
        self.0.as_ref().map(|saved| &saved.resources)
    }

    /// For when another replica may change the database.
    pub fn forget(&mut self) {
        self.0 = None;
    }

    /// Returns false if the database did not answer. It is not known then which settings it has,
    /// so there are none until this works.
    pub async fn save(
        &mut self,
        database: &Database,
        resources: &Resources,
        review: &Review,
    ) -> bool {
        let (caches, repos) = (&review.caches, &review.repos);
        let saved = self.0.take();
        if saved.is_none_or(|saved| (&saved.caches, &saved.repos) != (caches, repos))
            && let Err(error) = database.sync_settings(caches, repos).await
        {
            warn!(%error, "could not save the settings, retrying");
            return false;
        }
        self.0 = Some(Saved {
            caches: caches.clone(),
            repos: repos.clone(),
            resources: resources.clone(),
        });
        true
    }
}

#[cfg(test)]
#[path = "saved_settings_test.rs"]
mod tests;
