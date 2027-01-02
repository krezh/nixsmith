use nixsmith_core::{CacheName, StorePath, TrustLevel};
use sqlx::{query, query_as, query_scalar};
use uuid::Uuid;

use crate::plans::trust;
use crate::scheduling_lock::lock_scheduling;
use crate::token::{hash, new_token};
use crate::warnings::forget_warnings;
use crate::{Database, ScopeId};

/// What a pod does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Builds the derivations of a step.
    Step(i64),
    /// Evaluates the flake of a build.
    Evaluation(i64),
}

/// How a pod ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Finished,
    Lost,
    Cancelled,
}

/// One pod, for one step or one evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: Uuid,
    pub work: Work,
    pub cache: CacheName,
    /// Where its results go.
    pub scope: ScopeId,
    pub trust: TrustLevel,
    /// The repo whose code an evaluation may read, if it is still defined.
    pub repo: Option<i64>,
}

/// What proves that a request comes from an attempt's pod. Only its hash is stored, so this is
/// the only time it can be seen.
pub struct AttemptToken(String);

impl AttemptToken {
    /// Never log this.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Database {
    /// Returns nothing if the work was cancelled in the meantime.
    ///
    /// A new evaluation of a build replaces what an earlier one found.
    pub async fn start_attempt(
        &self,
        work: Work,
    ) -> Result<Option<(Uuid, AttemptToken)>, sqlx::Error> {
        let token = AttemptToken(new_token()?);
        let (step, build) = match work {
            Work::Step(id) => (Some(id), None),
            Work::Evaluation(id) => (None, Some(id)),
        };
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let started = match work {
            Work::Step(step) => {
                query("UPDATE steps SET state = 'running' WHERE id = $1 AND state = 'ready'")
                    .bind(step)
            }
            Work::Evaluation(build) => query(
                "UPDATE builds SET state = 'evaluating', evaluated_at = NULL, planned_at = NULL
                 WHERE id = $1 AND finished_at IS NULL",
            )
            .bind(build),
        };
        if started.execute(&mut *transaction).await?.rows_affected() == 0 {
            return Ok(None);
        }
        if let Some(build) = build {
            query("DELETE FROM outputs WHERE build_id = $1")
                .bind(build)
                .execute(&mut *transaction)
                .await?;
            forget_warnings(&mut transaction, build).await?;
        }
        let id = query_scalar(
            "INSERT INTO attempts (step_id, evaluated_build_id, token_hash)
             VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(step)
        .bind(build)
        .bind(hash(token.expose()))
        .fetch_one(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Some((id, token)))
    }

    /// Its token stops working at once.
    pub async fn end_attempt(
        &self,
        id: Uuid,
        ending: Ending,
        reason: Option<&str>,
    ) -> Result<(), sqlx::Error> {
        let state = match ending {
            Ending::Finished => "finished",
            Ending::Lost => "lost",
            Ending::Cancelled => "cancelled",
        };
        query(
            "UPDATE attempts SET state = $2, reason = $3, finished_at = now()
             WHERE id = $1 AND finished_at IS NULL",
        )
        .bind(id)
        .bind(state)
        .bind(reason)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Remembers on which node each pod runs.
    pub async fn record_nodes(&self, nodes: &[(Uuid, String)]) -> Result<(), sqlx::Error> {
        let (attempts, nodes): (Vec<Uuid>, Vec<&str>) =
            nodes.iter().map(|(id, node)| (*id, node.as_str())).unzip();
        query(
            "UPDATE attempts SET node = known.node
             FROM unnest($1::uuid[], $2::text[]) AS known (id, node)
             WHERE attempts.id = known.id AND attempts.node IS NULL",
        )
        .bind(attempts)
        .bind(nodes)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// The attempt that a token belongs to. Nothing once the attempt has ended.
    pub async fn find_attempt(&self, token: &str) -> Result<Option<Attempt>, sqlx::Error> {
        type Row = (
            Uuid,
            Option<i64>,
            Option<i64>,
            i64,
            bool,
            String,
            Option<i64>,
        );
        let row: Option<Row> = query_as(
            "SELECT attempts.id, attempts.step_id, attempts.evaluated_build_id,
                 scopes.id, scopes.pull_request IS NULL, caches.name, repos.id
             FROM attempts
             LEFT JOIN steps ON steps.id = attempts.step_id
             LEFT JOIN builds ON builds.id = attempts.evaluated_build_id
             LEFT JOIN repos ON repos.id = builds.repo_id AND repos.inactive_since IS NULL
             JOIN scopes ON scopes.id = coalesce(steps.scope_id, builds.scope_id)
             JOIN caches ON caches.id = scopes.cache_id
             WHERE attempts.token_hash = $1 AND attempts.finished_at IS NULL",
        )
        .bind(hash(token))
        .fetch_optional(self.pool())
        .await?;
        Ok(
            row.and_then(|(id, step, build, scope, is_trusted, cache, repo)| {
                Some(Attempt {
                    id,
                    work: step.map(Work::Step).or(build.map(Work::Evaluation))?,
                    cache: CacheName(cache),
                    scope: ScopeId(scope),
                    trust: trust(is_trusted),
                    repo,
                })
            }),
        )
    }

    /// Whether a derivation in the step has this path as an output.
    pub async fn step_builds(&self, step: i64, path: &StorePath) -> Result<bool, sqlx::Error> {
        query_scalar(
            "SELECT EXISTS (SELECT 1 FROM step_derivations
                 JOIN derivation_outputs USING (derivation_id)
                 WHERE step_id = $1 AND path = $2)",
        )
        .bind(step)
        .bind(path.as_str())
        .fetch_one(self.pool())
        .await
    }
}
