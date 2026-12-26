use std::collections::{HashMap, HashSet};

use nixsmith_core::{PullRequestCheck, PullRequestPolicy, PullRequestVerdict};
use nixsmith_forge::{HostError, PullRequest, PullRequestEvent};
use nixsmith_store::{Database, DecidedPullRequest, KnownPullRequest, PushResult};
use tracing::warn;

use crate::ServedRepo;

const NO_ANSWER: &str = "The git host did not say whether the author is part of the team. \
                         Nixsmith asks again soon";

#[derive(Debug, thiserror::Error)]
pub enum PullRequestError {
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("the database did not answer")]
    Database(#[from] nixsmith_store::Error),
}

/// Catches up with the git host. Returns false if another check is needed soon.
pub async fn sync_pull_requests(
    database: &Database,
    repo: &ServedRepo,
) -> Result<bool, PullRequestError> {
    let mut known = database.known_pull_requests(repo.id).await?;
    let open = match repo.pull_requests.enabled {
        true => repo.host.pull_requests(&repo.repo).await?,
        false => Vec::new(),
    };
    // Those that change from here on are left alone when they are recorded.
    let recent: HashSet<i64> = database
        .recent_pull_requests(repo.id)
        .await?
        .into_iter()
        .collect();
    let mut sync = Sync::new(database, repo);
    for found in &open {
        let known = known.remove(&found.number);
        let is_same = known.as_ref().is_some_and(|k| k.commit == found.commit);
        if recent.contains(&found.number) && !is_same {
            sync.is_complete = false;
            continue;
        }
        sync.update(found, known.as_ref()).await?;
    }
    for (number, known) in known {
        if repo.pull_requests.enabled && recent.contains(&number) {
            sync.is_complete = false;
            continue;
        }
        // A long list comes in pages, and one that is closed meanwhile moves the others forward,
        // so that some are on none of the pages. Only this answer is certain.
        let found = match repo.pull_requests.enabled {
            true => repo.host.pull_request(&repo.repo, number).await?,
            false => None,
        };
        if let Some(found) = found {
            sync.update(&found, Some(&known)).await?;
            continue;
        }
        sync.record(number, Some(&known), None).await?;
    }
    Ok(sync.is_complete)
}

/// Does the same for the one that an event is about. The host is asked for its state, because
/// events can arrive late or in another order.
pub async fn sync_pull_request(
    database: &Database,
    repo: &ServedRepo,
    event: &PullRequestEvent,
) -> Result<bool, PullRequestError> {
    let known = database.known_pull_requests(repo.id).await?;
    let known = known.get(&event.number);
    let found = repo.host.pull_request(&repo.repo, event.number).await?;
    if found.as_ref().map(|found| &found.commit) != event.commit.as_ref() {
        return Ok(false);
    }
    let mut sync = Sync::new(database, repo);
    match found {
        Some(found) => sync.update(&found, known).await?,
        None => sync.record(event.number, known, None).await?,
    }
    Ok(sync.is_complete)
}

struct Sync<'a> {
    database: &'a Database,
    repo: &'a ServedRepo,
    /// Who is on the team, as far as it was asked. Nothing if the host did not answer.
    team: HashMap<String, Option<bool>>,
    is_complete: bool,
}

impl<'a> Sync<'a> {
    fn new(database: &'a Database, repo: &'a ServedRepo) -> Self {
        Self {
            database,
            repo,
            team: HashMap::new(),
            is_complete: true,
        }
    }

    async fn update(
        &mut self,
        found: &PullRequest,
        known: Option<&KnownPullRequest>,
    ) -> Result<(), PullRequestError> {
        let policy = &self.repo.pull_requests;
        let check = policy.check(found.author.as_deref(), found.is_from_fork);
        // While a commit is built, its author still has to be allowed. What is finished stays.
        let was_allowed = known.filter(|k| k.commit == found.commit && k.refused.is_none());
        if was_allowed.is_some_and(|known| known.is_finished) {
            return Ok(());
        }
        let verdict = match check {
            PullRequestCheck::Allowed(trust) => PullRequestVerdict::Allowed(trust),
            PullRequestCheck::Refused(reason) => PullRequestVerdict::Refused(reason.into()),
            PullRequestCheck::IfOnTeam(trust) => {
                match self.is_on_team(found.author.as_deref()).await {
                    Some(true) => PullRequestVerdict::Allowed(trust),
                    Some(false) => {
                        PullRequestVerdict::Refused(PullRequestPolicy::NOT_ON_TEAM.into())
                    }
                    None => {
                        self.is_complete = false;
                        if was_allowed.is_some() {
                            return Ok(());
                        }
                        PullRequestVerdict::Refused(NO_ANSWER.into())
                    }
                }
            }
        };
        if was_allowed.is_some() && matches!(verdict, PullRequestVerdict::Allowed(_)) {
            return Ok(());
        }
        let decided = DecidedPullRequest {
            title: &found.title,
            author: found.author.as_deref(),
            commit: &found.commit,
            target_branch: &found.target_branch,
            verdict,
        };
        self.record(found.number, known, Some(&decided)).await
    }

    async fn is_on_team(&mut self, author: Option<&str>) -> Option<bool> {
        let author = author?;
        if let Some(answer) = self.team.get(author) {
            return *answer;
        }
        let answer = self.repo.host.can_write(&self.repo.repo, author).await;
        let answer = answer.map_err(|error| {
            let repo = &self.repo.repo;
            warn!(error = &error as &dyn std::error::Error, %repo, author,
                "could not ask who is on the team, retrying");
        });
        let answer = answer.ok();
        self.team.insert(author.into(), answer);
        answer
    }

    async fn record(
        &mut self,
        number: i64,
        known: Option<&KnownPullRequest>,
        wanted: Option<&DecidedPullRequest<'_>>,
    ) -> Result<(), PullRequestError> {
        let known = known.map(|known| known.build);
        let database = self.database;
        let result = database.record_pull_request(self.repo.id, number, known, wanted);
        if result.await? == PushResult::Unclear {
            self.is_complete = false;
        }
        Ok(())
    }
}
