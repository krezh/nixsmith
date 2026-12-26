use std::collections::{HashMap, HashSet};

use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::Database;
use crate::build_actions::{may_lack_results, retry};
use crate::scheduling_lock::lock_scheduling;

/// A branch that was created, moved or deleted, as a git host reported it.
#[derive(Clone, Debug)]
pub struct BranchPush<'a> {
    pub git_host: &'a str,
    /// The same if the host sends the event again.
    pub delivery: Option<&'a str>,
    pub repo: i64,
    pub branch: &'a str,
    /// Nothing if the branch is new.
    pub before: Option<&'a str>,
    /// Nothing if the branch was deleted.
    pub commit: Option<&'a str>,
    /// The message of the commit.
    pub message: Option<&'a str>,
    /// Who pushed.
    pub author: Option<&'a str>,
}

/// A commit that someone wants to have built.
#[derive(Clone, Copy, Debug)]
pub struct WantedBuild<'a> {
    pub repo: i64,
    pub commit: &'a str,
    pub message: Option<&'a str>,
    /// The branch that points to the commit, if its pushes are built too.
    pub branch: Option<WantedBranch<'a>>,
    pub started_by: &'a str,
}

#[derive(Clone, Copy, Debug)]
pub struct WantedBranch<'a> {
    pub name: &'a str,
    /// The commit that `branch_heads` returned for it before the git host was asked.
    pub known: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushResult {
    Recorded,
    /// Nothing new, or the repo is no longer defined.
    Known,
    /// Another push is missing or arrived out of order, so only the git host knows which commit
    /// is the newest. Nothing was changed.
    Unclear,
}

/// The commit of each branch.
pub type BranchHeads = HashMap<String, String>;

impl Database {
    /// Queues a build for the commit, unless there is one.
    pub async fn record_push(&self, push: &BranchPush<'_>) -> Result<PushResult, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let Some(cache) = cache_of(&mut transaction, push.repo).await? else {
            return Ok(PushResult::Known);
        };
        if let Some(delivery) = push.delivery
            && !is_new_event(&mut transaction, push.git_host, delivery).await?
        {
            return Ok(PushResult::Known);
        }
        let heads = heads(&mut transaction, push.repo).await?;
        let current = heads.get(push.branch).map(String::as_str);
        let result = if current == push.commit {
            PushResult::Known
        } else if current != push.before
            && (current.is_some() || was_deleted(&mut transaction, push).await?)
        {
            PushResult::Unclear
        } else {
            let build =
                move_branch(&mut transaction, push.repo, cache, push.branch, push.commit).await?;
            if let Some(build) = build {
                save_title(&mut transaction, build, push.message).await?;
                query(
                    "UPDATE build_refs SET author = $3
                     WHERE build_id = $1 AND kind = 'branch' AND name = $2",
                )
                .bind(build)
                .bind(push.branch)
                .bind(push.author)
                .execute(&mut *transaction)
                .await?;
            }
            PushResult::Recorded
        };
        transaction.commit().await?;
        Ok(result)
    }

    /// Queues a trusted build, or builds again what failed, was cancelled or is in no cache any
    /// more. Returns its id, or nothing if the repo is no longer defined.
    ///
    /// A branch that was pushed to in the meantime stays where it is, and then the build belongs
    /// to no branch.
    pub async fn start_build(&self, wanted: &WantedBuild<'_>) -> Result<Option<i64>, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let Some(cache) = cache_of(&mut transaction, wanted.repo).await? else {
            return Ok(None);
        };
        let commit = wanted.commit;
        if let Some(WantedBranch { name, known }) = wanted.branch {
            let connection = &mut transaction;
            let heads = heads(connection, wanted.repo).await?;
            let current = heads.get(name).map(String::as_str);
            let recent = recent_branches(connection, wanted.repo).await?;
            let is_same = current == known && !recent.iter().any(|branch| branch == name);
            if is_same && current != Some(commit) {
                move_branch(connection, wanted.repo, cache, name, Some(commit)).await?;
            }
        }
        let build = add_build(&mut transaction, wanted.repo, cache, commit).await?;
        save_title(&mut transaction, build, wanted.message).await?;
        let finished = ["failed", "cancelled", "succeeded"];
        retry(&mut transaction, build, &finished).await?;
        query("UPDATE builds SET started_by = $2 WHERE id = $1 AND finished_at IS NULL")
            .bind(build)
            .bind(wanted.started_by)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(Some(build))
    }

    /// The commits that the branches of a repo were last seen at.
    pub async fn branch_heads(&self, repo: i64) -> Result<BranchHeads, sqlx::Error> {
        heads(&mut *self.pool().acquire().await?, repo).await
    }

    /// Catches up with the git host, for pushes whose event never arrived. `known` is what
    /// `branch_heads` returned before the host was asked.
    ///
    /// Returns false if some branches changed too recently to tell which side is newer.
    pub async fn sync_branches(
        &self,
        repo: i64,
        known: &BranchHeads,
        on_host: &BranchHeads,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let Some(cache) = cache_of(&mut transaction, repo).await? else {
            return Ok(true);
        };
        let current = heads(&mut transaction, repo).await?;
        let recent = recent_branches(&mut transaction, repo).await?;
        let branches: HashSet<&String> = current.keys().chain(on_host.keys()).collect();
        let mut is_complete = true;
        for branch in branches {
            let (now, wanted) = (current.get(branch), on_host.get(branch));
            if now == wanted {
                continue;
            }
            if now != known.get(branch) || recent.contains(branch) {
                is_complete = false;
                continue;
            }
            let commit = wanted.map(String::as_str);
            move_branch(&mut transaction, repo, cache, branch, commit).await?;
        }
        transaction.commit().await?;
        Ok(is_complete)
    }
}

/// Nothing if the repo is not defined.
pub(crate) async fn cache_of(
    connection: &mut PgConnection,
    repo: i64,
) -> Result<Option<i64>, sqlx::Error> {
    query_scalar("SELECT cache_id FROM repos WHERE id = $1 AND inactive_since IS NULL")
        .bind(repo)
        .fetch_optional(connection)
        .await
}

async fn is_new_event(
    connection: &mut PgConnection,
    git_host: &str,
    delivery: &str,
) -> Result<bool, sqlx::Error> {
    query("DELETE FROM events WHERE received_at < now() - interval '30 days'")
        .execute(&mut *connection)
        .await?;
    let added =
        query("INSERT INTO events (git_host, delivery_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(git_host)
            .bind(delivery)
            .execute(connection)
            .await?;
    Ok(added.rows_affected() == 1)
}

/// Whether the branch was known before, if it is not there now. A push to it can be older than
/// its end.
async fn was_deleted(
    connection: &mut PgConnection,
    push: &BranchPush<'_>,
) -> Result<bool, sqlx::Error> {
    query_scalar(
        "SELECT EXISTS (SELECT 1 FROM build_refs
             WHERE repo_id = $1 AND kind = 'branch' AND name = $2)",
    )
    .bind(push.repo)
    .bind(push.branch)
    .fetch_one(connection)
    .await
}

async fn heads(connection: &mut PgConnection, repo: i64) -> Result<BranchHeads, sqlx::Error> {
    let rows: Vec<(String, String)> = query_as(
        "SELECT name, commit_id FROM build_refs JOIN builds ON builds.id = build_id
         WHERE build_refs.repo_id = $1 AND kind = 'branch' AND is_current",
    )
    .bind(repo)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Branches that moved in the last minute. A git host may answer with an older state for a moment
/// after a push.
async fn recent_branches(
    connection: &mut PgConnection,
    repo: i64,
) -> Result<Vec<String>, sqlx::Error> {
    query_scalar(
        "SELECT name FROM build_refs WHERE repo_id = $1 AND kind = 'branch'
             AND moved_at > now() - interval '1 minute'",
    )
    .bind(repo)
    .fetch_all(connection)
    .await
}

/// The first line of a commit message, or as much of it as is shown.
pub(crate) fn first_line(message: &str) -> String {
    const MAX: usize = 300;
    let line = message.trim_start().lines().next().unwrap_or_default();
    let line = line.chars().filter(|letter| *letter != '\0');
    line.take(MAX).collect()
}

pub(crate) async fn save_title(
    connection: &mut PgConnection,
    build: i64,
    message: Option<&str>,
) -> Result<(), sqlx::Error> {
    query("UPDATE builds SET title = $2 WHERE id = $1 AND title IS NULL")
        .bind(build)
        .bind(message.map(first_line))
        .execute(connection)
        .await?;
    Ok(())
}

/// Returns the trusted build of a commit, which is new if there is none.
pub(crate) async fn add_build(
    connection: &mut PgConnection,
    repo: i64,
    cache: i64,
    commit: &str,
) -> Result<i64, sqlx::Error> {
    query("INSERT INTO scopes (cache_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(cache)
        .execute(&mut *connection)
        .await?;
    query(
        "INSERT INTO builds (repo_id, scope_id, commit_id)
         SELECT $1, id, $3 FROM scopes WHERE cache_id = $2 AND scopes.repo_id IS NULL
         ON CONFLICT (repo_id, commit_id, scope_id) DO NOTHING",
    )
    .bind(repo)
    .bind(cache)
    .bind(commit)
    .execute(&mut *connection)
    .await?;
    query_scalar(
        "SELECT builds.id FROM builds JOIN scopes ON scopes.id = scope_id
         WHERE builds.repo_id = $1 AND commit_id = $3
             AND cache_id = $2 AND scopes.repo_id IS NULL",
    )
    .bind(repo)
    .bind(cache)
    .bind(commit)
    .fetch_one(connection)
    .await
}

/// Returns the build of the commit.
async fn move_branch(
    connection: &mut PgConnection,
    repo: i64,
    cache: i64,
    branch: &str,
    commit: Option<&str>,
) -> Result<Option<i64>, sqlx::Error> {
    query(
        "UPDATE build_refs SET is_current = false, moved_at = now()
         WHERE repo_id = $1 AND kind = 'branch' AND name = $2 AND is_current",
    )
    .bind(repo)
    .bind(branch)
    .execute(&mut *connection)
    .await?;
    let Some(commit) = commit else {
        return Ok(None);
    };
    let build = add_build(connection, repo, cache, commit).await?;
    let may_lack_results = may_lack_results(connection, build).await?;
    query(
        "INSERT INTO build_refs (build_id, repo_id, kind, name) VALUES ($1, $2, 'branch', $3)
         ON CONFLICT (build_id, kind, name) DO UPDATE SET is_current = true, moved_at = now()",
    )
    .bind(build)
    .bind(repo)
    .bind(branch)
    .execute(&mut *connection)
    .await?;
    // It was cancelled when the branch moved on, and now the branch is back.
    retry(connection, build, &["cancelled"]).await?;
    if may_lack_results {
        retry(connection, build, &["succeeded"]).await?;
    }
    Ok(Some(build))
}
