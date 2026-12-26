use std::sync::Arc;

use futures::StreamExt;
use futures::stream::{Fuse, SelectAll, select_all};
use kube::{Client, ResourceExt};
use nixsmith_api::{CacheNotes, ServedCaches, ServedRepos};
use nixsmith_k8s::{
    ChangeStream, Resources, Review, WorkerPods, review, set_repository_status, watch,
    watch_secrets,
};
use nixsmith_store::{Change, Database, ObjectStorage};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::broadcast::{Receiver, Sender as Broadcast};
use tokio::sync::watch::Sender;
use tokio::time::Instant;
use tracing::warn;

use crate::cache_controller::{self, LoadedCaches};
use crate::git_hosts::GitHosts;
use crate::input_credentials::MissingCredentials;
use crate::repo_checks::{Reports, Targets};
use crate::role::Role;
use crate::saved_settings::SavedSettings;
use crate::scheduler::Scheduler;
use crate::served_repos::served_repos;
use crate::wake::{RETRY, SETTLE, until};

/// What the controller found, for the other parts of the server.
pub struct Published {
    pub caches: Sender<ServedCaches>,
    pub cache_notes: Sender<CacheNotes>,
    pub repos: Sender<ServedRepos>,
    /// Nothing while another replica leads.
    pub targets: Sender<Option<Targets>>,
    /// For planning. Nothing while another replica leads, or until the settings are saved.
    pub settings: Sender<Option<Resources>>,
}

impl Published {
    /// Stops everything that only the replica that leads may do.
    fn step_down(&self) {
        self.targets.send_replace(None);
        self.settings.send_replace(None);
    }
}

/// Follows the resources and the builds. Every replica serves the caches, and the one that leads
/// also keeps the database and the conditions up to date, and runs the builds.
pub struct Controller {
    pub database: Database,
    pub storage: ObjectStorage,
    pub client: Client,
    pub published: Published,
    pub reports: Arc<Reports>,
    pub scheduler: Scheduler<WorkerPods>,
    pub changes: Broadcast<Change>,
}

/// Everything that can start a round.
struct Events {
    settings: Fuse<SelectAll<ChangeStream>>,
    pods: Fuse<ChangeStream>,
    changes: Receiver<Change>,
}

struct State {
    role: Role,
    hosts: GitHosts,
    caches: LoadedCaches,
    missing_credentials: MissingCredentials,
    saved: SavedSettings,
}

impl Controller {
    /// Never ends.
    pub async fn run(&self) {
        let (watched, resources) = watch(&self.client);
        let mut events = Events {
            settings: select_all([resources, watch_secrets(&self.client)]).fuse(),
            pods: self.scheduler.pods.changes().fuse(),
            changes: self.changes.subscribe(),
        };
        let mut state = State {
            role: Role::new(&self.database, &self.storage),
            hosts: GitHosts::default(),
            caches: LoadedCaches::default(),
            missing_credentials: MissingCredentials::default(),
            saved: SavedSettings::default(),
        };
        // Whether the settings have to be applied, which takes longer than checking the builds.
        let mut is_new = true;
        loop {
            // Until every resource is known, only the next one of them helps.
            let mut next = None;
            if let Some(resources) = watched.resources() {
                (is_new, next) = self.round(&mut state, &resources, is_new).await;
            }
            is_new |= self.wait(&mut state.role, &mut events, next).await;
        }
    }

    /// Returns whether the settings have to be applied again, and when the next round is due if
    /// nothing happens before.
    async fn round(
        &self,
        state: &mut State,
        resources: &Resources,
        is_new: bool,
    ) -> (bool, Option<Instant>) {
        let led = state.role.leads();
        let leads = state.role.check().await;
        if led && !leads {
            self.published.step_down();
        }
        let applies = is_new || led != leads;
        let is_applied = !applies || self.apply(state, resources, leads).await;
        let mut next = None;
        if leads && let Some(resources) = state.saved.resources() {
            let served = self.published.caches.borrow().clone();
            let missing = &state.missing_credentials;
            match self.scheduler.check(resources, &served, missing).await {
                Ok(wait) => next = wait.map(|wait| Instant::now() + wait),
                Err(error) => {
                    let error = &error as &dyn std::error::Error;
                    warn!(error, "could not check the builds, retrying");
                    next = Some(Instant::now() + RETRY);
                }
            }
        }
        if !is_applied {
            let retry = Instant::now() + RETRY;
            next = Some(next.map_or(retry, |next| next.min(retry)));
        }
        (!is_applied, next)
    }

    /// Returns false if something did not answer.
    async fn apply(&self, state: &mut State, resources: &Resources, leads: bool) -> bool {
        let (client, published) = (&self.client, &self.published);
        let review = review(resources);
        let mut is_complete = true;
        if leads {
            let (missing, repositories) = (&mut state.missing_credentials, &resources.repositories);
            is_complete &= missing.update(client, repositories, &self.reports).await;
            let (saved, database) = (&mut state.saved, &self.database);
            is_complete &= saved.save(database, resources, &review).await
                && self.write_conditions(&review).await;
        } else {
            state.saved.forget();
        }
        published
            .settings
            .send_replace(state.saved.resources().cloned());
        is_complete &= state.hosts.update(client, &resources.git_hosts).await;
        match self.database.repo_ids(&review.repos).await {
            Ok(ids) => {
                let hosts = state.hosts.all();
                let repos = served_repos(resources, &review.repos, &ids, &hosts);
                published.repos.send_replace(repos.clone());
                let targets = Targets { repos, hosts };
                published.targets.send_replace(leads.then_some(targets));
            }
            Err(error) => {
                warn!(%error, "could not read the repos, retrying");
                is_complete = false;
            }
        }
        let (caches, notes) = (&published.caches, &published.cache_notes);
        let loaded = &mut state.caches;
        is_complete &=
            cache_controller::apply(client, &resources.caches, loaded, caches, notes, leads).await;
        is_complete
    }

    async fn write_conditions(&self, review: &Review) -> bool {
        let mut is_complete = true;
        for (repository, conditions) in &review.conditions {
            let name = repository.name_any();
            let conditions = [&conditions[..], &self.reports.of(&name)].concat();
            let written = set_repository_status(&self.client, repository, &conditions).await;
            if let Err(error) = written {
                warn!(%error, name, "could not write the status, retrying");
                is_complete = false;
            }
        }
        is_complete
    }

    /// Waits for a reason for the next round. Returns whether settings changed.
    async fn wait(&self, role: &mut Role, events: &mut Events, next: Option<Instant>) -> bool {
        let mut is_new = false;
        let mut start = None;
        loop {
            tokio::select! {
                () = until(start) => return is_new,
                () = until(next) => return is_new,
                () = role.changed() => {
                    is_new = true;
                    if !role.leads() {
                        self.published.step_down();
                    }
                }
                () = self.reports.changed() => is_new = true,
                Some(change) = events.settings.next() => {
                    if let Err(error) = change {
                        warn!(%error, "watching the resources failed, retrying");
                        continue;
                    }
                    is_new = true;
                }
                Some(change) = events.pods.next() => {
                    if let Err(error) = change {
                        warn!(%error, "watching the pods failed, retrying");
                        continue;
                    }
                }
                change = events.changes.recv() => match change {
                    Ok(Change::Builds) => {}
                    Ok(Change::Settings | Change::Unknown) | Err(RecvError::Lagged(_)) => {
                        is_new = true;
                    }
                    Ok(Change::Memory | Change::Checks | Change::Pushes | Change::Log(_)) => {
                        continue;
                    }
                    Err(RecvError::Closed) => return is_new,
                },
            }
            start.get_or_insert_with(|| Instant::now() + SETTLE);
        }
    }
}

#[cfg(test)]
#[path = "controller_test.rs"]
mod tests;
