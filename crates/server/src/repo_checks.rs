use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::{StreamExt, stream};
use nixsmith_api::{PullRequestError, ServedRepo, ServedRepos, sync_pull_requests};
use nixsmith_forge::{GitHost, HostError, RepoRef, WantedWebhook, WebhookKey};
use nixsmith_k8s::NewCondition;
use nixsmith_store::{BranchHeads, Change, Database, ReadyWebhook};
use tokio::sync::{Notify, broadcast, watch};
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::wake::{changed, until};

/// How often webhooks are repaired and missed pushes found.
const INTERVAL: Duration = Duration::from_secs(10 * 60);
const RETRY: Duration = Duration::from_secs(60);
/// Branches that changed in the last minute are left to the next check.
const RECENT: Duration = Duration::from_secs(70);
const AT_ONCE: usize = 8;

/// How the work with the git host goes for each repo, by the name of its resource.
#[derive(Default)]
pub struct Reports {
    conditions: Mutex<HashMap<String, Vec<NewCondition>>>,
    is_new: Notify,
}

impl Reports {
    pub fn of(&self, repo: &str) -> Vec<NewCondition> {
        let reports = self
            .conditions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        reports.get(repo).cloned().unwrap_or_default()
    }

    /// Waits for a report that says something new.
    pub async fn changed(&self) {
        self.is_new.notified().await;
    }

    /// Conditions of other types stay.
    pub fn set(&self, repo: &str, conditions: Vec<NewCondition>) {
        let mut reports = self
            .conditions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let known = reports.entry(repo.into()).or_default();
        for condition in conditions {
            match known.iter_mut().find(|old| old.type_ == condition.type_) {
                Some(old) if *old == condition => continue,
                Some(old) => *old = condition,
                None => known.push(condition),
            }
            self.is_new.notify_one();
        }
    }
}

/// What to check.
#[derive(Clone)]
pub struct Targets {
    pub repos: ServedRepos,
    /// Also those without repos, to remove their webhooks.
    pub hosts: HashMap<String, Arc<dyn GitHost>>,
}

/// Does some work for as long as there are targets. Stops it at once when there are none, because
/// another replica may do the same by now, and then returns nothing.
pub async fn while_leading<T>(
    targets: &watch::Receiver<Option<Targets>>,
    work: impl Future<Output = T>,
) -> Option<T> {
    let mut targets = targets.clone();
    tokio::select! {
        result = work => Some(result),
        _ = targets.wait_for(Option::is_none) => None,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("the database did not answer")]
    Database(#[from] nixsmith_store::Error),
}

impl From<PullRequestError> for CheckError {
    fn from(error: PullRequestError) -> Self {
        match error {
            PullRequestError::Host(error) => Self::Host(error),
            PullRequestError::Database(error) => Self::Database(error),
        }
    }
}

/// Keeps the webhooks as they should be, and finds pushes and pull requests whose event never
/// arrived.
pub struct RepoChecker {
    pub database: Database,
    pub key: WebhookKey,
    /// Where git hosts reach this server.
    pub public_url: String,
    pub reports: Arc<Reports>,
}

impl RepoChecker {
    /// Works only while there are targets, which only the replica that leads gets.
    pub async fn run(
        &self,
        mut targets: watch::Receiver<Option<Targets>>,
        mut changes: broadcast::Receiver<Change>,
    ) {
        let mut checked = HashMap::new();
        loop {
            let current = targets.borrow_and_update().clone();
            let mut next = None;
            if let Some(current) = current {
                let check = self.check(&current, &mut checked);
                let Some(result) = while_leading(&targets, check).await else {
                    continue;
                };
                let wait = result.unwrap_or_else(|error| {
                    warn!(%error, "could not check the repos, retrying");
                    Some(RETRY)
                });
                next = wait.map(|wait| Instant::now() + wait);
            } else {
                checked.clear();
            }
            tokio::select! {
                result = targets.changed() => if result.is_err() {
                    return;
                },
                () = changed(&mut changes, |change| change == Change::Checks) => {}
                () = until(next) => {}
            }
        }
    }

    /// Returns when the next check is due.
    async fn check(
        &self,
        targets: &Targets,
        checked: &mut HashMap<i64, ServedRepo>,
    ) -> Result<Option<Duration>, nixsmith_store::Error> {
        let due = self.database.repos_to_check().await?;
        let repos = targets.repos.iter();
        let repos: Vec<_> = repos
            .filter(|(_, repo)| due.contains(&repo.id) || checked.get(&repo.id) != Some(repo))
            .collect();
        let mut shared = HashMap::new();
        for (_, repo) in &repos {
            if repo.host.has_shared_webhook() && !shared.contains_key(&repo.git_host) {
                let mut others = targets.repos.values();
                let pull_requests = others
                    .any(|other| other.git_host == repo.git_host && other.pull_requests.enabled);
                let webhook = self.webhook(repo, pull_requests).await;
                shared.insert(repo.git_host.clone(), webhook);
            }
        }
        let shared = &shared;
        stream::iter(&repos)
            .for_each_concurrent(AT_ONCE, |(name, repo)| async move {
                let webhook = shared.get(&repo.git_host).cloned();
                if let Err(error) = self.check_repo(name, repo, webhook).await {
                    warn!(%error, repo = %repo.repo, "could not check a repo, retrying");
                }
            })
            .await;
        checked.extend(repos.into_iter().map(|(_, repo)| (repo.id, repo.clone())));
        checked.retain(|id, _| targets.repos.values().any(|repo| repo.id == *id));
        self.remove_leftover(targets).await?;
        let repos: Vec<i64> = targets.repos.values().map(|repo| repo.id).collect();
        let next = self.database.next_repo_check(&repos).await?;
        // What is still due could not be checked now.
        Ok(next.map(|next| if next.is_zero() { RETRY } else { next }))
    }

    async fn check_repo(
        &self,
        name: &str,
        repo: &ServedRepo,
        webhook: Option<NewCondition>,
    ) -> Result<(), nixsmith_store::Error> {
        self.database.start_repo_check(repo.id, INTERVAL).await?;
        // The webhook first, so that no push falls between the two.
        let webhook = match webhook {
            Some(webhook) => webhook,
            None => self.webhook(repo, repo.pull_requests.enabled).await,
        };
        let branches = self.branches(repo).await;
        // After the branches, which still work if the app may not read pull requests.
        let pull_requests = sync_pull_requests(&self.database, repo).await;
        let pull_requests = pull_requests.map_err(CheckError::from);
        let synced = branches.and_then(|done| Ok(pull_requests? && done));
        let wait = match &synced {
            Ok(true) => None,
            Ok(false) => Some(RECENT),
            Err(_) => Some(RETRY),
        };
        let wait = if webhook.status { wait } else { Some(RETRY) };
        if let Some(wait) = wait {
            self.database.check_repo_in(repo.id, wait).await?;
        }
        let message = "The git host answers";
        let connected = condition("Connected", "Connected", message, repo, synced.err());
        self.reports.set(name, vec![connected, webhook]);
        Ok(())
    }

    async fn webhook(&self, repo: &ServedRepo, pull_requests: bool) -> NewCondition {
        let error = self.ensure_webhook(repo, pull_requests).await.err();
        if let Some(error) = &error {
            let id = webhook_owner(repo);
            let reason = error.to_string();
            let saved = self.database.webhook_failed(&repo.git_host, id, &reason);
            if let Err(error) = saved.await {
                warn!(%error, "could not save the state of a webhook");
            }
        }
        condition(
            "WebhookReady",
            "Ready",
            "The webhook is set up",
            repo,
            error,
        )
    }

    async fn ensure_webhook(
        &self,
        repo: &ServedRepo,
        pull_requests: bool,
    ) -> Result<(), CheckError> {
        let (git_host, id) = (&repo.git_host, webhook_owner(repo));
        let state = self.database.webhook(git_host, id).await?;
        // Ids of another server may be those of webhooks that are not Nixsmith's.
        let state = state.filter(|state| state.host_url.as_deref() == Some(repo.host.url()));
        let state = state.unwrap_or_default();
        let host_url = repo.host.url();
        let secret = self
            .key
            .secret(git_host, host_url, id, repo.webhook_rotation);
        let fingerprint = secret.fingerprint();
        let address = format!("{}/webhooks/{git_host}", self.public_url);
        let wanted = WantedWebhook {
            address: id.map_or(address.clone(), |id| format!("{address}/{id}")),
            has_secret: state.secret_fingerprint.as_ref() == Some(&fingerprint),
            secret,
            known_id: state.host_id,
            pull_requests,
        };
        let host_id = repo.host.ensure_webhook(&repo.repo, &wanted).await?;
        let ready = ReadyWebhook {
            host_id: &host_id,
            host_url: repo.host.url(),
            rotation: repo.webhook_rotation,
            secret_fingerprint: &fingerprint,
        };
        Ok(self.database.webhook_ready(git_host, id, &ready).await?)
    }

    /// Returns false if another check is needed soon.
    async fn branches(&self, repo: &ServedRepo) -> Result<bool, CheckError> {
        let known = self.database.branch_heads(repo.id).await?;
        let heads = repo.host.heads(&repo.repo).await?;
        let default_branch = &heads.default_branch;
        self.database
            .save_default_branch(repo.id, default_branch)
            .await?;
        let wanted = heads.branches.into_iter();
        let wanted: BranchHeads = wanted
            .filter(|branch| repo.wants(&heads.default_branch, &branch.name))
            .map(|branch| (branch.name, branch.commit))
            .collect();
        let synced = self.database.sync_branches(repo.id, &known, &wanted);
        Ok(synced.await?)
    }

    /// Removes the webhooks of repos that are no longer defined.
    async fn remove_leftover(&self, targets: &Targets) -> Result<(), nixsmith_store::Error> {
        for webhook in self.database.leftover_webhooks().await? {
            let repo = RepoRef {
                owner: webhook.owner,
                name: webhook.name,
            };
            let host = targets.hosts.get(&webhook.git_host);
            let result = match host.filter(|host| host.url() == webhook.host_url) {
                Some(host) => host.remove_webhook(&repo, &webhook.host_id).await,
                None if webhook.is_old => Err(HostError::NotFound("the git host".into())),
                None => continue,
            };
            let git_host = &webhook.git_host;
            match result {
                Ok(()) => info!(%repo, git_host, "removed the webhook of a repo"),
                Err(error) if webhook.is_old => {
                    let id = webhook.host_id;
                    error!(%error, %repo, git_host, id, "gave up removing a webhook, delete it by hand");
                }
                Err(error) => {
                    warn!(%error, %repo, git_host, "could not remove a webhook, retrying");
                    let reason = error.to_string();
                    self.database
                        .webhook_failed(git_host, Some(webhook.repo_id), &reason)
                        .await?;
                    continue;
                }
            }
            self.database.forget_webhook(webhook.repo_id).await?;
        }
        Ok(())
    }
}

/// Nothing if all repos of the git host share the webhook.
fn webhook_owner(repo: &ServedRepo) -> Option<i64> {
    (!repo.host.has_shared_webhook()).then_some(repo.id)
}

pub fn condition(
    type_: &'static str,
    good: &'static str,
    message: &str,
    repo: &ServedRepo,
    error: Option<CheckError>,
) -> NewCondition {
    let Some(error) = error else {
        return NewCondition {
            type_,
            status: true,
            reason: good,
            message: message.into(),
        };
    };
    let details = &error as &dyn Error;
    warn!(error = details, repo = %repo.repo, condition = type_, "a repo has a problem, retrying");
    NewCondition {
        type_,
        status: false,
        reason: match &error {
            CheckError::Host(error) => error.reason(),
            CheckError::Database(_) => "DatabaseUnreachable",
        },
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests;
