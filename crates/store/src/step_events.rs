use nixsmith_core::{BuilderEvent, EventBatch, StorePath};
use sqlx::{PgConnection, query, query_scalar};
use uuid::Uuid;

use crate::events::new_events;
use crate::scheduling_lock::lock_scheduling;
use crate::settle::settle;
use crate::{Database, RecordEventsError};

impl Database {
    /// Stores what a builder did, and that it is alive. As with evaluators, events may be
    /// repeated.
    pub async fn record_step(
        &self,
        attempt: Uuid,
        step: i64,
        batch: &EventBatch<BuilderEvent>,
    ) -> Result<(), RecordEventsError> {
        let mut transaction = self.pool().begin().await?;
        if !batch.events.is_empty() {
            lock_scheduling(&mut transaction).await?;
        }
        let events = new_events(&mut transaction, attempt, batch).await?;
        for event in events {
            match event {
                BuilderEvent::Started { derivation } => {
                    let change = "state = 'building', started_at = now()";
                    update(&mut transaction, step, derivation, change, None).await?;
                }
                BuilderEvent::Succeeded { derivation } => {
                    if !is_uploaded(&mut transaction, step, derivation).await? {
                        return Err(RecordEventsError::MissingOutputs(derivation.clone()));
                    }
                    let change = "state = 'succeeded', finished_at = now()";
                    update(&mut transaction, step, derivation, change, None).await?;
                }
                BuilderEvent::Failed { derivation, reason } => {
                    let change = "state = 'failed', finished_at = now()";
                    update(&mut transaction, step, derivation, change, Some(reason)).await?;
                }
                BuilderEvent::Finished => finish(&mut transaction, attempt, step).await?,
            }
        }
        if !events.is_empty() {
            settle(&mut transaction).await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

/// Leaves a derivation alone if it is finished.
async fn update(
    connection: &mut PgConnection,
    step: i64,
    derivation: &StorePath,
    change: &'static str,
    reason: Option<&str>,
) -> Result<(), RecordEventsError> {
    let id: Option<i64> = query_scalar(
        "SELECT derivation_id FROM step_derivations
         JOIN derivations ON derivations.id = derivation_id
         WHERE step_id = $1 AND path::text = $2",
    )
    .bind(step)
    .bind(derivation.as_str())
    .fetch_optional(&mut *connection)
    .await?;
    let id = id.ok_or_else(|| RecordEventsError::NotInStep(derivation.clone()))?;
    query(sqlx::AssertSqlSafe(format!(
        "UPDATE step_derivations SET {change}, reason = $3
         WHERE step_id = $1 AND derivation_id = $2 AND state IN ('waiting', 'building')"
    )))
    .bind(step)
    .bind(id)
    .bind(reason)
    .execute(connection)
    .await?;
    Ok(())
}

async fn is_uploaded(
    connection: &mut PgConnection,
    step: i64,
    derivation: &StorePath,
) -> Result<bool, sqlx::Error> {
    query_scalar(
        "SELECT NOT EXISTS (
             SELECT 1 FROM derivations
             JOIN derivation_outputs ON derivation_id = derivations.id
             WHERE derivations.path::text = $2 AND NOT EXISTS (
                 SELECT 1 FROM cache_paths JOIN steps USING (scope_id)
                 WHERE steps.id = $1 AND cache_paths.path = derivation_outputs.path))",
    )
    .bind(step)
    .bind(derivation.as_str())
    .fetch_one(connection)
    .await
}

async fn finish(
    connection: &mut PgConnection,
    attempt: Uuid,
    step: i64,
) -> Result<(), RecordEventsError> {
    // What depends on something that failed is finished too.
    settle(connection).await?;
    let is_unfinished: bool = query_scalar(
        "SELECT EXISTS (SELECT 1 FROM step_derivations
             WHERE step_id = $1 AND state IN ('waiting', 'building'))",
    )
    .bind(step)
    .fetch_one(&mut *connection)
    .await?;
    if is_unfinished {
        return Err(RecordEventsError::Unfinished);
    }
    query("UPDATE attempts SET state = 'finished', finished_at = now() WHERE id = $1")
        .bind(attempt)
        .execute(&mut *connection)
        .await?;
    query("UPDATE steps SET state = 'finished', finished_at = now() WHERE id = $1")
        .bind(step)
        .execute(connection)
        .await?;
    Ok(())
}

/// Counts what a lost pod uploaded but could not report any more.
pub(crate) async fn keep_uploaded(
    connection: &mut PgConnection,
    step: i64,
) -> Result<(), sqlx::Error> {
    query(
        "UPDATE step_derivations SET state = 'succeeded', finished_at = now()
         WHERE step_id = $1 AND state IN ('waiting', 'building') AND NOT EXISTS (
             SELECT 1 FROM derivation_outputs AS output
             WHERE output.derivation_id = step_derivations.derivation_id AND NOT EXISTS (
                 SELECT 1 FROM cache_paths
                 WHERE cache_paths.scope_id = step_derivations.scope_id
                     AND cache_paths.path = output.path))",
    )
    .bind(step)
    .execute(connection)
    .await?;
    Ok(())
}
