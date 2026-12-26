//! Tells git hosts how the builds of their commits go.

mod wording;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures::{StreamExt, stream};
use nixsmith_api::ServedRepo;
use nixsmith_forge::HostError;
use nixsmith_store::{Change, Database, StatusUpdate};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::warn;

use crate::repo_checks::{CheckError, Reports, Targets, condition, while_leading};
use crate::wake::{RETRY, changed, until};

/// How many failed outputs of a commit get a status of their own.
const MAX_FAILURES: u16 = 20;
/// How long a git host that does not answer is left alone.
const PAUSE: Duration = Duration::from_secs(30);

pub struct StatusSender {
    pub database: Database,
    /// Where the links go.
    pub public_url: String,
    pub reports: Arc<Reports>,
}

/// An update that may be sent now, with the repo and the name of its resource.
type Due<'a> = (&'a str, &'a ServedRepo, StatusUpdate);

impl StatusSender {
    /// Works only while there are targets, which only the replica that leads gets.
    pub async fn run(
        &self,
        mut targets: watch::Receiver<Option<Targets>>,
        mut changes: broadcast::Receiver<Change>,
    ) {
        let mut paused = HashMap::new();
        loop {
            let current = targets.borrow_and_update().clone();
            let mut next = None;
            if let Some(current) = current {
                let send = self.send(&current, &mut paused);
                let Some(sent) = while_leading(&targets, send).await else {
                    continue;
                };
                next = sent.unwrap_or_else(|error| {
                    warn!(%error, "could not read or save commit statuses, retrying");
                    Some(Instant::now() + RETRY)
                });
            } else {
                paused.clear();
            }
            tokio::select! {
                result = targets.changed() => if result.is_err() {
                    return;
                },
                () = changed(&mut changes, |change| change == Change::Builds) => {}
                () = until(next) => {}
            }
        }
    }

    /// Sends what is due, and returns when to look again. `paused` has the git hosts that get no
    /// requests until some time.
    async fn send(
        &self,
        targets: &Targets,
        paused: &mut HashMap<String, Instant>,
    ) -> Result<Option<Instant>, nixsmith_store::Error> {
        let now = Instant::now();
        paused.retain(|_, end| *end > now);
        let repos = targets.repos.iter();
        let repos: HashMap<i64, (&str, &ServedRepo)> = repos
            .filter(|(_, repo)| !paused.contains_key(&repo.git_host))
            .map(|(name, repo)| (repo.id, (name.as_str(), repo)))
            .collect();
        let ids: Vec<i64> = repos.keys().copied().collect();
        let mut next = paused.values().min().copied();
        let mut due: HashMap<&str, Vec<Due<'_>>> = HashMap::new();
        for update in self.database.status_updates(&ids).await? {
            let Some((name, repo)) = repos.get(&update.repo) else {
                continue;
            };
            if update.wait.is_zero() {
                let updates = due.entry(&repo.git_host).or_default();
                updates.push((name, repo, update));
            } else {
                let end = now + update.wait;
                next = Some(next.map_or(end, |next| next.min(end)));
            }
        }
        if due.is_empty() {
            return Ok(next);
        }
        // A host that is slow does not hold up the others.
        let hosts = stream::iter(due).map(|(host, updates)| async move {
            let pause = self.send_to_host(&updates).await?;
            Ok(pause.map(|pause| (host.to_owned(), Instant::now() + pause)))
        });
        let count = targets.hosts.len().max(1);
        let results: Vec<Result<_, nixsmith_store::Error>> =
            hosts.buffer_unordered(count).collect().await;
        for result in results {
            paused.extend(result?);
        }
        // What was sent now can already be out of date, or has to be sent again later.
        Ok(Some(Instant::now()))
    }

    /// One after the other, as GitHub asks for. Returns for how long the host wants no more.
    async fn send_to_host(
        &self,
        updates: &[Due<'_>],
    ) -> Result<Option<Duration>, nixsmith_store::Error> {
        for (name, repo, update) in updates {
            let error = match self.send_update(repo, update).await {
                Ok(()) => None,
                Err(CheckError::Database(error)) => return Err(error),
                Err(CheckError::Host(error)) => Some(error),
            };
            let pause = match &error {
                Some(HostError::Busy(wait)) => Some(*wait),
                Some(HostError::Unreachable(_)) => Some(PAUSE),
                _ => None,
            };
            match (&error, pause) {
                (None, _) => self.database.status_update_done(update).await?,
                (Some(_), None) => self.database.status_update_failed(update).await?,
                // It is not the fault of this update.
                (Some(_), Some(_)) => {}
            }
            let message = "The git host shows the results of builds";
            let error = error.map(CheckError::from);
            let sent = condition("StatusesSent", "Sent", message, repo, error);
            self.reports.set(name, vec![sent]);
            if pause.is_some() {
                return Ok(pause);
            }
        }
        Ok(None)
    }

    async fn send_update(
        &self,
        repo: &ServedRepo,
        update: &StatusUpdate,
    ) -> Result<(), CheckError> {
        let database = &self.database;
        let result = database.commit_result(update.repo, &update.commit, MAX_FAILURES);
        let Some(result) = result.await? else {
            return Ok(());
        };
        for status in wording::wanted(&result, &self.public_url) {
            if !result.sent.contains(&status) {
                let sent = repo.host.set_status(&repo.repo, &update.commit, &status);
                sent.await?;
                database
                    .status_sent(update.repo, &update.commit, &status)
                    .await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
