use std::time::Duration;

use nixsmith_core::{CacheName, TrustLevel};
use sqlx::{query, query_as};
use uuid::Uuid;

use crate::Database;
use crate::plans::trust;
use crate::scheduling_lock::lock_scheduling;
use crate::settle::settle;
use crate::step_events::keep_uploaded;

/// A step that could run now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingStep {
    pub step: i64,
    pub cache: CacheName,
    pub trust: TrustLevel,
    /// The oldest unfinished build that needs it.
    pub build: i64,
    pub waiting_builds: i64,
    /// The Repository resource of that build, which decides the limits and the pod's settings.
    pub repo: String,
    /// Bytes for its pod, if not the usual limit.
    pub memory: Option<u64>,
}

/// A step that has a pod, or should have one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningStep {
    pub attempt: Uuid,
    pub step: i64,
    /// The Repository resource it counts towards.
    pub repo: Option<String>,
    /// Time since the pod was last heard, or since the attempt started.
    pub silent: Duration,
    pub lost_before: u32,
    /// How many derivations are being built right now.
    pub building: i64,
    /// Bytes that its pod has, if not the usual limit.
    pub memory: Option<u64>,
}

/// What happens with a step whose pod is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepEnding {
    /// Another pod builds what is not finished.
    Retry(String),
    /// The same, with this many bytes of memory for the pod.
    MoreMemory { memory: u64, reason: String },
    /// What was being built failed for this reason. Another pod builds the rest.
    FailBuilding(String),
    /// Everything unfinished fails.
    FailAll(String),
}

impl Database {
    pub async fn waiting_steps(&self) -> Result<Vec<WaitingStep>, sqlx::Error> {
        type Row = (i64, String, bool, i64, i64, String, Option<i64>);
        let rows: Vec<Row> = query_as(
            "SELECT steps.id, caches.name, pull_request IS NULL, min(builds.id), count(*),
                 (array_agg(repos.resource_name ORDER BY builds.id))[1], memory
             FROM steps
             JOIN build_steps ON step_id = steps.id
             JOIN builds ON builds.id = build_id
             JOIN repos ON repos.id = builds.repo_id
             JOIN scopes ON scopes.id = steps.scope_id
             JOIN caches ON caches.id = scopes.cache_id
             WHERE steps.state = 'ready' AND builds.finished_at IS NULL
                 AND repos.inactive_since IS NULL
             GROUP BY steps.id, caches.name, pull_request",
        )
        .fetch_all(self.pool())
        .await?;
        let steps = rows.into_iter().map(
            |(step, cache, trusted, build, waiting_builds, repo, memory)| WaitingStep {
                step,
                cache: CacheName(cache),
                trust: trust(trusted),
                build,
                waiting_builds,
                repo,
                memory: memory.map(i64::unsigned_abs),
            },
        );
        Ok(steps.collect())
    }

    pub async fn running_steps(&self) -> Result<Vec<RunningStep>, sqlx::Error> {
        type Row = (Uuid, i64, Option<String>, f64, i64, i64, Option<i64>);
        let rows: Vec<Row> = query_as(
            "SELECT attempts.id, steps.id, resource_name,
                 extract(epoch FROM now() - coalesce(heartbeat_at, attempts.created_at))::float8,
                 (SELECT count(*) FROM attempts AS earlier
                  WHERE earlier.step_id = steps.id AND earlier.state = 'lost'),
                 (SELECT count(*) FROM step_derivations AS d
                  WHERE d.step_id = steps.id AND d.state = 'building'),
                 memory
             FROM attempts
             JOIN steps ON steps.id = attempts.step_id
             LEFT JOIN repos ON repos.id = steps.repo_id
             WHERE attempts.finished_at IS NULL",
        )
        .fetch_all(self.pool())
        .await?;
        let steps =
            rows.into_iter()
                .map(
                    |(attempt, step, repo, silent, lost, building, memory)| RunningStep {
                        attempt,
                        step,
                        repo,
                        silent: Duration::from_secs_f64(silent.max(0.0)),
                        lost_before: u32::try_from(lost).unwrap_or(u32::MAX),
                        building,
                        memory: memory.map(i64::unsigned_abs),
                    },
                );
        Ok(steps.collect())
    }

    /// Makes a step count towards the pod limit of the build's repo.
    pub async fn assign_step(&self, step: i64, build: i64) -> Result<(), sqlx::Error> {
        query(
            "UPDATE steps SET repo_id = (SELECT repo_id FROM builds WHERE id = $2) WHERE id = $1",
        )
        .bind(step)
        .bind(build)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Remembers how much memory the pod of a step really has and uses.
    pub async fn record_memory(
        &self,
        attempt: Uuid,
        step: i64,
        limit: u64,
        used: u64,
    ) -> Result<(), sqlx::Error> {
        query("UPDATE steps SET memory = $2 WHERE id = $1")
            .bind(step)
            .bind(limit.cast_signed())
            .execute(self.pool())
            .await?;
        query(
            "UPDATE attempts SET memory_limit = $2, memory_used = $3,
                 memory_growths = memory_growths + (memory_limit IS NOT NULL AND memory_limit < $2)::integer
             WHERE id = $1",
        )
        .bind(attempt)
        .bind(limit.cast_signed())
        .bind(used.cast_signed())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Ends the attempt of a step whose pod did not finish it. Does nothing if it has ended.
    pub async fn end_step(
        &self,
        attempt: Uuid,
        step: i64,
        ending: &StepEnding,
    ) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let (state, reason) = match ending {
            StepEnding::Retry(reason) | StepEnding::FailAll(reason) => ("lost", reason),
            StepEnding::MoreMemory { reason, .. } | StepEnding::FailBuilding(reason) => {
                ("finished", reason)
            }
        };
        let ended = query(
            "UPDATE attempts SET state = $2, reason = $3, finished_at = now()
             WHERE id = $1 AND finished_at IS NULL",
        )
        .bind(attempt)
        .bind(state)
        .bind(reason)
        .execute(&mut *transaction)
        .await?;
        if ended.rows_affected() == 0 {
            return Ok(());
        }
        keep_uploaded(&mut transaction, step).await?;
        let more_memory = match ending {
            StepEnding::MoreMemory { memory, .. } => Some(memory.cast_signed()),
            _ => None,
        };
        let fails: &[&str] = match ending {
            StepEnding::Retry(_) | StepEnding::MoreMemory { .. } => &[],
            StepEnding::FailBuilding(_) => &["building"],
            StepEnding::FailAll(_) => &["waiting", "building"],
        };
        query(
            "UPDATE step_derivations SET state = 'failed', reason = $2, finished_at = now()
             WHERE step_id = $1 AND state = ANY ($3)",
        )
        .bind(step)
        .bind(reason)
        .bind(fails)
        .execute(&mut *transaction)
        .await?;
        query(
            "UPDATE step_derivations SET state = 'waiting', started_at = NULL
             WHERE step_id = $1 AND state = 'building'",
        )
        .bind(step)
        .execute(&mut *transaction)
        .await?;
        query(
            "UPDATE steps SET state = 'ready', memory = coalesce($2, memory)
             WHERE id = $1 AND state = 'running'",
        )
        .bind(step)
        .bind(more_memory)
        .execute(&mut *transaction)
        .await?;
        settle(&mut transaction).await?;
        transaction.commit().await
    }
}
