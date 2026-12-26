use sqlx::{PgConnection, query};

use crate::Database;
use crate::scheduling_lock::lock_scheduling;

impl Database {
    /// Works out what follows from what is known: which derivations cannot be built any more,
    /// which steps can start, and which outputs and builds are finished. Safe to repeat.
    pub async fn settle(&self) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        settle(&mut transaction).await?;
        transaction.commit().await
    }
}

/// The transaction has to hold the scheduling lock.
pub(crate) async fn settle(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    cancel_unneeded_steps(connection).await?;
    while fail_dependents(connection).await? > 0 {}
    advance_steps(connection).await?;
    update_outputs(connection).await?;
    finish_builds(connection).await
}

/// A running step goes on, since its results may be useful later.
async fn cancel_unneeded_steps(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    query(
        "WITH unneeded AS (
             UPDATE steps SET state = 'cancelled', finished_at = now()
             WHERE state IN ('waiting', 'ready') AND NOT EXISTS (
                 SELECT 1 FROM build_steps JOIN builds ON builds.id = build_id
                 WHERE step_id = steps.id AND builds.finished_at IS NULL)
             RETURNING id)
         UPDATE step_derivations SET state = 'cancelled', finished_at = now()
         FROM unneeded WHERE step_id = unneeded.id AND state IN ('waiting', 'building')",
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// One level at a time. Each names the derivation that failed first.
async fn fail_dependents(connection: &mut PgConnection) -> Result<u64, sqlx::Error> {
    let failed = query(
        "UPDATE step_derivations SET state = 'dependency_failed', finished_at = now(),
             failed_dependency_id = failed.first_id
         FROM (
             SELECT DISTINCT ON (waiting.step_id, waiting.derivation_id)
                 waiting.step_id, waiting.derivation_id,
                 coalesce(input.failed_dependency_id, input.derivation_id) AS first_id
             FROM step_derivations AS waiting
             JOIN derivation_inputs AS edge ON edge.derivation_id = waiting.derivation_id
             LEFT JOIN step_inputs AS other
                 ON other.step_id = waiting.step_id AND other.input_id = edge.input_id
             JOIN step_derivations AS input ON input.derivation_id = edge.input_id
                 AND input.step_id = coalesce(other.from_step_id, waiting.step_id)
             WHERE waiting.state = 'waiting' AND input.state IN ('failed', 'dependency_failed')
             ORDER BY waiting.step_id, waiting.derivation_id, first_id
         ) AS failed
         WHERE step_derivations.step_id = failed.step_id
             AND step_derivations.derivation_id = failed.derivation_id",
    )
    .execute(connection)
    .await?;
    Ok(failed.rows_affected())
}

async fn advance_steps(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    query(
        "UPDATE steps SET state = 'finished', finished_at = now()
         WHERE state IN ('waiting', 'ready') AND NOT EXISTS (
             SELECT 1 FROM step_derivations
             WHERE step_id = steps.id AND state IN ('waiting', 'building'))",
    )
    .execute(&mut *connection)
    .await?;
    query(
        "UPDATE steps SET state = 'ready'
         WHERE state = 'waiting' AND NOT EXISTS (
             SELECT 1 FROM step_inputs
             JOIN step_derivations AS input ON input.step_id = from_step_id
                 AND input.derivation_id = input_id
             WHERE step_inputs.step_id = steps.id AND input.state IN ('waiting', 'building'))",
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// After a retry several steps can have the same derivation. The newest one counts.
async fn update_outputs(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    query(
        "UPDATE outputs SET state = current.state, reason = current.reason
         FROM (
             SELECT DISTINCT ON (outputs.id) outputs.id, step.state,
                 coalesce(first.name || ' failed', step.reason) AS reason
             FROM outputs
             JOIN builds ON builds.id = outputs.build_id
             JOIN build_steps ON build_steps.build_id = builds.id
             JOIN step_derivations AS step ON step.step_id = build_steps.step_id
                 AND step.derivation_id = outputs.derivation_id
             LEFT JOIN derivations AS first ON first.id = step.failed_dependency_id
             WHERE builds.state = 'building' AND builds.planned_at IS NOT NULL
                 AND outputs.state IN ('waiting', 'building')
             ORDER BY outputs.id, step.step_id DESC
         ) AS current
         WHERE outputs.id = current.id AND outputs.state <> current.state",
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn finish_builds(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    query(
        "UPDATE builds SET finished_at = now(), state = CASE WHEN EXISTS (
                 SELECT 1 FROM outputs
                 WHERE build_id = builds.id AND outputs.state NOT IN ('succeeded', 'skipped'))
             THEN 'failed' ELSE 'succeeded' END
         WHERE state = 'building' AND planned_at IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM outputs
             WHERE build_id = builds.id AND outputs.state IN ('waiting', 'building'))",
    )
    .execute(connection)
    .await?;
    Ok(())
}
