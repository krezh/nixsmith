use std::time::Duration;

use nixsmith_core::CommitStatus;
use nixsmith_core::views::{BuildSummary, WorkState};
use nixsmith_core::words::NAMES;
use sqlx::{query, query_as, query_scalar};

use crate::Database;
use crate::views::decode;

/// A commit whose statuses changed since the git host was last told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusUpdate {
    pub repo: i64,
    pub commit: String,
    pub version: i64,
    /// How long until it may be sent.
    pub wait: Duration,
}

/// All that the statuses of a commit depend on.
#[derive(Clone, Debug)]
pub struct CommitResult {
    pub build: BuildSummary,
    /// Those with a status already, and some that failed.
    pub outputs: Vec<OutputResult>,
    /// Nothing until it is known what the caches have.
    pub to_build: Option<FirstOutputs>,
    /// Those of `to_build` that are built.
    pub built: FirstOutputs,
    /// What the git host was last told.
    pub sent: Vec<CommitStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputResult {
    pub attribute: String,
    pub state: WorkState,
    pub reason: Option<String>,
    /// Without a derivation, nothing was built for it and there is no log.
    pub has_derivation: bool,
}

/// Systems come before the others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstOutputs {
    /// The attributes of as many as [`NAMES`].
    pub first: Vec<String>,
    pub total: u64,
}

impl Database {
    /// What still has to be sent for these repos. An update that did not work is given up after a
    /// day, for example because the commit is gone.
    pub async fn status_updates(&self, repos: &[i64]) -> Result<Vec<StatusUpdate>, sqlx::Error> {
        let rows: Vec<(i64, String, i64, f64)> = query_as(
            "SELECT repo_id, commit_id, version,
                 greatest(coalesce(extract(epoch FROM tried_at - now() + CASE
                     WHEN failures > 0
                         THEN least(interval '10 seconds' * power(2, least(failures, 10) - 1),
                             interval '15 minutes')
                     WHEN EXISTS (SELECT 1 FROM builds
                             WHERE builds.repo_id = status_updates.repo_id
                                 AND builds.commit_id = status_updates.commit_id
                                 AND finished_at IS NULL)
                         THEN interval '10 seconds'
                     ELSE interval '0' END), 0), 0)::float8
             FROM status_updates
             WHERE version <> sent_version AND repo_id = ANY ($1)
                 AND changed_at > now() - interval '1 day'
             ORDER BY changed_at",
        )
        .bind(repos)
        .fetch_all(self.pool())
        .await?;
        let updates = rows.into_iter();
        let updates = updates.map(|(repo, commit, version, wait)| StatusUpdate {
            repo,
            commit,
            version,
            wait: Duration::from_secs_f64(wait),
        });
        Ok(updates.collect())
    }

    /// Nothing if the commit has no build any more.
    ///
    /// Several builds can have the same commit. A trusted one counts first, and one that was
    /// refused last. Otherwise anyone could replace the result of a commit by opening a pull
    /// request with it.
    pub async fn commit_result(
        &self,
        repo: i64,
        commit: &str,
        max_failures: u16,
    ) -> Result<Option<CommitResult>, sqlx::Error> {
        let build: Option<i64> = query_scalar(
            "SELECT builds.id FROM builds JOIN scopes ON scopes.id = scope_id
             WHERE builds.repo_id = $1 AND commit_id = $2
             ORDER BY scopes.repo_id IS NOT NULL, state = 'not_allowed', builds.id DESC LIMIT 1",
        )
        .bind(repo)
        .bind(commit)
        .fetch_optional(self.pool())
        .await?;
        let Some(build) = build else {
            return Ok(None);
        };
        let Some(summary) = self.build_summary(build, false).await? else {
            return Ok(None);
        };
        let is_planned = query_scalar("SELECT planned_at IS NOT NULL FROM builds WHERE id = $1");
        let is_planned: Option<bool> = is_planned.bind(build).fetch_optional(self.pool()).await?;
        let to_build = self.first_outputs(build, false).await?;
        let built = self.first_outputs(build, true).await?;
        let sent = self.sent_statuses(repo, commit).await?;
        let known: Vec<&str> = sent.iter().filter_map(|s| s.output.as_deref()).collect();
        // Those with a status come first, so that others do not take their place.
        let rows: Vec<(String, String, Option<String>, bool)> = query_as(
            "SELECT attribute, state, reason, derivation_id IS NOT NULL FROM outputs
             WHERE build_id = $1 AND (attribute = ANY ($2) OR id IN (
                 SELECT id FROM outputs
                 WHERE build_id = $1 AND state IN ('failed', 'dependency_failed')
                 ORDER BY attribute = ANY ($2) DESC, state = 'failed' DESC, attribute LIMIT $3))
             ORDER BY attribute",
        )
        .bind(build)
        .bind(&known)
        .bind(i64::from(max_failures))
        .fetch_all(self.pool())
        .await?;
        let outputs = rows.into_iter();
        let outputs = outputs.map(|(attribute, state, reason, has_derivation)| {
            Ok(OutputResult {
                attribute,
                state: decode(&state)?,
                reason,
                has_derivation,
            })
        });
        Ok(Some(CommitResult {
            build: summary,
            outputs: outputs.collect::<Result<_, sqlx::Error>>()?,
            to_build: is_planned.unwrap_or_default().then_some(to_build),
            built,
            sent,
        }))
    }

    /// What the build had to build itself.
    async fn first_outputs(
        &self,
        build: i64,
        only_built: bool,
    ) -> Result<FirstOutputs, sqlx::Error> {
        let (first, total): (Option<Vec<String>>, i64) = query_as(
            "SELECT (array_agg(attribute ORDER BY attribute LIKE 'nixosConfigurations.%' DESC,
                     attribute))[:$3], count(*)
             FROM outputs
             WHERE build_id = $1 AND derivation_id IS NOT NULL AND NOT was_in_cache
                 AND CASE WHEN $2 THEN state = 'succeeded' ELSE state <> 'skipped' END",
        )
        .bind(build)
        .bind(only_built)
        .bind(i32::try_from(NAMES).unwrap_or(i32::MAX))
        .fetch_one(self.pool())
        .await?;
        Ok(FirstOutputs {
            first: first.unwrap_or_default(),
            total: u64::try_from(total).unwrap_or_default(),
        })
    }

    async fn sent_statuses(
        &self,
        repo: i64,
        commit: &str,
    ) -> Result<Vec<CommitStatus>, sqlx::Error> {
        let rows: Vec<(String, String, String, String)> = query_as(
            "SELECT output, state, description, url FROM sent_statuses
             WHERE repo_id = $1 AND commit_id = $2 ORDER BY output",
        )
        .bind(repo)
        .bind(commit)
        .fetch_all(self.pool())
        .await?;
        let statuses = rows.into_iter().map(|(output, state, description, url)| {
            Ok(CommitStatus {
                output: Some(output).filter(|output| !output.is_empty()),
                state: decode(&state)?,
                description,
                url,
            })
        });
        statuses.collect()
    }

    /// Remembers what the git host was told.
    pub async fn status_sent(
        &self,
        repo: i64,
        commit: &str,
        status: &CommitStatus,
    ) -> Result<(), sqlx::Error> {
        // The commit can have been forgotten meanwhile.
        query(
            "INSERT INTO sent_statuses (repo_id, commit_id, output, state, description, url)
             SELECT repo_id, commit_id, $3, $4, $5, $6 FROM status_updates
             WHERE repo_id = $1 AND commit_id = $2
             ON CONFLICT (repo_id, commit_id, output) DO UPDATE
                 SET state = $4, description = $5, url = $6",
        )
        .bind(repo)
        .bind(commit)
        .bind(status.output.as_deref().unwrap_or_default())
        .bind(status.state.name())
        .bind(&status.description)
        .bind(&status.url)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// What changed since the update was read is still to be sent.
    pub async fn status_update_done(&self, update: &StatusUpdate) -> Result<(), sqlx::Error> {
        query(
            "UPDATE status_updates SET sent_version = $3, tried_at = now(), failures = 0
             WHERE repo_id = $1 AND commit_id = $2",
        )
        .bind(update.repo)
        .bind(&update.commit)
        .bind(update.version)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Tries it again later, and waits longer each time.
    pub async fn status_update_failed(&self, update: &StatusUpdate) -> Result<(), sqlx::Error> {
        query(
            "UPDATE status_updates SET tried_at = now(), failures = failures + 1
             WHERE repo_id = $1 AND commit_id = $2",
        )
        .bind(update.repo)
        .bind(&update.commit)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Forgets the statuses of commits whose builds are deleted.
    pub async fn delete_old_statuses(&self) -> Result<(), sqlx::Error> {
        query(
            "DELETE FROM status_updates WHERE NOT EXISTS (
                 SELECT 1 FROM builds WHERE builds.repo_id = status_updates.repo_id
                     AND builds.commit_id = status_updates.commit_id)",
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }
}
