use std::collections::HashMap;

use nixsmith_core::{PullRequestVerdict, TrustLevel};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::build_actions::{RunningPods, end_build, may_lack_results, retry};
use crate::pushes::{add_build, cache_of, save_title};
use crate::scheduling_lock::lock_scheduling;
use crate::{Database, PushResult};

/// The build that an open pull request is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownPullRequest {
    pub build: i64,
    pub commit: String,
    pub is_finished: bool,
    /// It was not built, for this reason.
    pub refused: Option<String>,
}

/// By number.
pub type KnownPullRequests = HashMap<i64, KnownPullRequest>;

/// An open pull request, and whether to build it.
#[derive(Clone, Debug)]
pub struct DecidedPullRequest<'a> {
    pub title: &'a str,
    pub author: Option<&'a str>,
    pub commit: &'a str,
    pub target_branch: &'a str,
    pub verdict: PullRequestVerdict,
}

impl Database {
    /// The open pull requests, as they were last seen.
    pub async fn known_pull_requests(&self, repo: i64) -> Result<KnownPullRequests, sqlx::Error> {
        known(&mut *self.pool().acquire().await?, repo).await
    }

    /// The numbers of those that changed so recently that the git host may still show an older
    /// state in a list.
    pub async fn recent_pull_requests(&self, repo: i64) -> Result<Vec<i64>, sqlx::Error> {
        query_scalar(
            "SELECT DISTINCT name::bigint FROM build_refs
             WHERE repo_id = $1 AND kind = 'pull_request'
                 AND moved_at > now() - interval '1 minute'",
        )
        .bind(repo)
        .fetch_all(self.pool())
        .await
    }

    /// Moves a pull request to the build of its newest commit, which is queued if it is new. One
    /// that is not wanted is closed.
    ///
    /// Changes nothing if it is no longer at the build that is `known`, because then the decision
    /// may be about an older commit.
    pub async fn record_pull_request(
        &self,
        repo: i64,
        number: i64,
        known_build: Option<i64>,
        wanted: Option<&DecidedPullRequest<'_>>,
    ) -> Result<PushResult, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let Some(cache) = cache_of(&mut transaction, repo).await? else {
            return Ok(PushResult::Known);
        };
        let current = known(&mut transaction, repo).await?.remove(&number);
        let current = current.map(|current| current.build);
        if current != known_build {
            return Ok(PushResult::Unclear);
        }
        if current.is_none() {
            forget_results(&mut transaction, repo, number).await?;
        }
        let build = match wanted {
            Some(wanted) => Some(find_build(&mut transaction, repo, cache, number, wanted).await?),
            None => None,
        };
        if build != current {
            query(
                "UPDATE build_refs SET is_current = false, moved_at = now()
                 WHERE repo_id = $1 AND kind = 'pull_request' AND name = $2 AND is_current",
            )
            .bind(repo)
            .bind(number.to_string())
            .execute(&mut *transaction)
            .await?;
        }
        if let (Some(build), Some(wanted)) = (build, wanted)
            && Some(build) != current
        {
            save_title(&mut transaction, build, Some(wanted.title)).await?;
            query(
                "INSERT INTO build_refs (build_id, repo_id, kind, name, target_branch, author)
                 VALUES ($1, $2, 'pull_request', $3, $4, $5)
                 ON CONFLICT (build_id, kind, name) DO UPDATE SET is_current = true,
                     moved_at = now(), target_branch = excluded.target_branch",
            )
            .bind(build)
            .bind(repo)
            .bind(number.to_string())
            .bind(wanted.target_branch)
            .bind(wanted.author)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(PushResult::Recorded)
    }
}

async fn known(connection: &mut PgConnection, repo: i64) -> Result<KnownPullRequests, sqlx::Error> {
    let rows: Vec<(i64, i64, String, bool, bool, Option<String>)> = query_as(
        "SELECT name::bigint, builds.id, commit_id, finished_at IS NOT NULL,
             state = 'not_allowed', reason
         FROM build_refs JOIN builds ON builds.id = build_id
         WHERE build_refs.repo_id = $1 AND kind = 'pull_request' AND is_current",
    )
    .bind(repo)
    .fetch_all(connection)
    .await?;
    let known = rows.into_iter();
    let known = known.map(|(number, build, commit, is_finished, is_refused, reason)| {
        let known = KnownPullRequest {
            build,
            commit,
            is_finished,
            refused: is_refused.then(|| reason.unwrap_or_default()),
        };
        (number, known)
    });
    Ok(known.collect())
}

/// While a pull request is closed, clean-up removes the results in its scope. So when it is opened
/// again, its earlier builds count as not evaluated.
async fn forget_results(
    connection: &mut PgConnection,
    repo: i64,
    number: i64,
) -> Result<(), sqlx::Error> {
    query(
        "UPDATE builds SET evaluated_at = NULL FROM scopes
         WHERE scopes.id = scope_id AND scopes.repo_id = $1 AND pull_request = $2
             AND finished_at IS NOT NULL",
    )
    .bind(repo)
    .bind(number)
    .execute(connection)
    .await?;
    Ok(())
}

async fn find_build(
    connection: &mut PgConnection,
    repo: i64,
    cache: i64,
    number: i64,
    wanted: &DecidedPullRequest<'_>,
) -> Result<i64, sqlx::Error> {
    let commit = wanted.commit;
    let reason = match &wanted.verdict {
        PullRequestVerdict::Allowed(TrustLevel::Trusted) => {
            let build = add_build(connection, repo, cache, commit).await?;
            // It was cancelled when the pull request moved on, and now it is back.
            retry(connection, build, &["cancelled"]).await?;
            if may_lack_results(connection, build).await? {
                retry(connection, build, &["succeeded"]).await?;
            }
            return Ok(build);
        }
        PullRequestVerdict::Allowed(TrustLevel::Untrusted) => {
            // Untrusted code never starts a trusted build again.
            let trusted: Option<i64> = query_scalar(
                "SELECT builds.id FROM builds JOIN scopes ON scopes.id = scope_id
                 WHERE builds.repo_id = $1 AND commit_id = $2 AND cache_id = $3
                     AND scopes.repo_id IS NULL AND state <> 'cancelled'",
            )
            .bind(repo)
            .bind(commit)
            .bind(cache)
            .fetch_optional(&mut *connection)
            .await?;
            if let Some(trusted) = trusted {
                return Ok(trusted);
            }
            None
        }
        PullRequestVerdict::Refused(reason) => Some(reason.as_str()),
    };
    // Also what is refused is recorded there, so that it is never taken for a trusted build.
    let build = add_untrusted_build(connection, repo, cache, number, commit, reason).await?;
    match reason {
        None => {
            let is_evaluated: bool =
                query_scalar("SELECT evaluated_at IS NOT NULL FROM builds WHERE id = $1")
                    .bind(build)
                    .fetch_one(&mut *connection)
                    .await?;
            let mut states = vec!["cancelled", "not_allowed"];
            if may_lack_results(connection, build).await? {
                states.push("succeeded");
            }
            if !is_evaluated {
                states.push("failed");
            }
            retry(connection, build, &states).await?;
        }
        Some(reason) => {
            end_build(connection, build, "not_allowed", reason, RunningPods::Stop).await?;
            query(
                "UPDATE builds SET state = 'not_allowed', reason = $2
                 WHERE id = $1 AND (state IN ('cancelled', 'not_allowed') OR evaluated_at IS NULL)
                     AND (state, reason) IS DISTINCT FROM ('not_allowed', $2)",
            )
            .bind(build)
            .bind(reason)
            .execute(connection)
            .await?;
        }
    }
    Ok(build)
}

/// Returns the pull request's own build of a commit. A new one is queued, or refused at once if
/// there is a reason, so that no pod can start in between.
async fn add_untrusted_build(
    connection: &mut PgConnection,
    repo: i64,
    cache: i64,
    number: i64,
    commit: &str,
    refused: Option<&str>,
) -> Result<i64, sqlx::Error> {
    query(
        "INSERT INTO scopes (cache_id, repo_id, pull_request) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(cache)
    .bind(repo)
    .bind(number)
    .execute(&mut *connection)
    .await?;
    let scope: i64 = query_scalar(
        "SELECT id FROM scopes WHERE cache_id = $1 AND repo_id = $2 AND pull_request = $3",
    )
    .bind(cache)
    .bind(repo)
    .bind(number)
    .fetch_one(&mut *connection)
    .await?;
    query(
        "INSERT INTO builds (repo_id, scope_id, commit_id, state, reason, finished_at)
         VALUES ($1, $2, $3, CASE WHEN $4::text IS NULL THEN 'queued' ELSE 'not_allowed' END, $4,
             CASE WHEN $4 IS NOT NULL THEN now() END)
         ON CONFLICT (repo_id, commit_id, scope_id) DO NOTHING",
    )
    .bind(repo)
    .bind(scope)
    .bind(commit)
    .bind(refused)
    .execute(&mut *connection)
    .await?;
    query_scalar("SELECT id FROM builds WHERE repo_id = $1 AND scope_id = $2 AND commit_id = $3")
        .bind(repo)
        .bind(scope)
        .bind(commit)
        .fetch_one(connection)
        .await
}
