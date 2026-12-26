use std::time::Duration;

use nixsmith_core::{CacheName, TrustLevel};
use sqlx::{query, query_as};
use uuid::Uuid;

use crate::build_actions::end_build;
use crate::plans::trust;
use crate::scheduling_lock::lock_scheduling;
use crate::{Database, RunningPods};

/// A build whose flake has to be evaluated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingEvaluation {
    pub build: i64,
    pub commit: String,
    /// The Repository resource.
    pub repo: String,
    pub cache: CacheName,
    pub trust: TrustLevel,
}

/// An evaluation that has a pod, or should have one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningEvaluation {
    pub attempt: Uuid,
    pub build: i64,
    /// Time since the pod was last heard, or since the attempt started.
    pub silent: Duration,
    /// How many attempts were lost before this one, since the last retry.
    pub lost_before: u32,
    /// The Repository resource.
    pub repo: String,
}

impl Database {
    /// Oldest first. Builds of repos that are no longer defined wait until they return.
    pub async fn waiting_evaluations(&self) -> Result<Vec<WaitingEvaluation>, sqlx::Error> {
        let rows: Vec<(i64, String, String, String, bool)> = query_as(
            "SELECT builds.id, commit_id, resource_name, caches.name, pull_request IS NULL
             FROM builds
             JOIN repos ON repos.id = builds.repo_id
             JOIN scopes ON scopes.id = builds.scope_id
             JOIN caches ON caches.id = scopes.cache_id
             WHERE state IN ('queued', 'evaluating') AND repos.inactive_since IS NULL
                 AND NOT EXISTS (SELECT 1 FROM attempts
                     WHERE evaluated_build_id = builds.id AND finished_at IS NULL)
             ORDER BY builds.created_at, builds.id",
        )
        .fetch_all(self.pool())
        .await?;
        let waiting = rows.into_iter();
        Ok(waiting
            .map(
                |(build, commit, repo, cache, is_trusted)| WaitingEvaluation {
                    build,
                    commit,
                    repo,
                    cache: CacheName(cache),
                    trust: trust(is_trusted),
                },
            )
            .collect())
    }

    pub async fn running_evaluations(&self) -> Result<Vec<RunningEvaluation>, sqlx::Error> {
        let rows: Vec<(Uuid, i64, f64, i64, String)> = query_as(
            "SELECT attempts.id, builds.id,
                 extract(epoch FROM now() - coalesce(heartbeat_at, attempts.created_at))::float8,
                 (SELECT count(*) FROM attempts AS earlier
                  WHERE earlier.evaluated_build_id = builds.id AND earlier.state = 'lost'
                      AND earlier.created_at > coalesce(retried_at, '-infinity')),
                 resource_name
             FROM attempts
             JOIN builds ON builds.id = evaluated_build_id
             JOIN repos ON repos.id = builds.repo_id
             WHERE attempts.finished_at IS NULL",
        )
        .fetch_all(self.pool())
        .await?;
        let running = rows.into_iter();
        Ok(running
            .map(
                |(attempt, build, silent, lost_before, repo)| RunningEvaluation {
                    attempt,
                    build,
                    silent: Duration::from_secs_f64(silent.max(0.0)),
                    lost_before: u32::try_from(lost_before).unwrap_or(u32::MAX),
                    repo,
                },
            )
            .collect())
    }

    /// Gives up on an evaluation whose pod is lost. Returns false and changes nothing if the
    /// attempt has ended, since its last event can arrive at any time.
    pub async fn fail_evaluation(
        &self,
        attempt: Uuid,
        build: i64,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let ended = query(
            "UPDATE attempts SET state = 'lost', reason = $2, finished_at = now()
             WHERE id = $1 AND finished_at IS NULL",
        )
        .bind(attempt)
        .bind(reason)
        .execute(&mut *transaction)
        .await?;
        if ended.rows_affected() == 0 {
            return Ok(false);
        }
        let reason = format!("The evaluation failed: {reason}");
        end_build(
            &mut transaction,
            build,
            "failed",
            &reason,
            RunningPods::Finish,
        )
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Does nothing if the build has ended already.
    pub async fn fail_build(&self, build: i64, reason: &str) -> Result<(), sqlx::Error> {
        query(
            "UPDATE builds SET state = 'failed', reason = $2, finished_at = now()
             WHERE id = $1 AND finished_at IS NULL",
        )
        .bind(build)
        .bind(reason)
        .execute(self.pool())
        .await?;
        query(
            "UPDATE outputs SET state = 'cancelled'
             WHERE build_id = $1 AND state IN ('waiting', 'building')
                 AND EXISTS (SELECT 1 FROM builds WHERE id = $1 AND finished_at IS NOT NULL)",
        )
        .bind(build)
        .execute(self.pool())
        .await?;
        Ok(())
    }
}
