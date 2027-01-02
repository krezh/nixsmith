use nixsmith_core::{EventBatch, WorkerEvent};
use sqlx::{PgConnection, query};
use uuid::Uuid;

use crate::events::new_events;
use crate::flake_caches::save_flake_caches;
use crate::pushes::first_line;
use crate::warnings::save_warnings;
use crate::{Database, RecordEventsError, ScopeId};

impl Database {
    /// Stores what an evaluator found, and that it is alive. Events it sent before are ignored,
    /// so it can repeat them if it got no answer.
    pub async fn record_evaluation(
        &self,
        attempt: Uuid,
        build: i64,
        readable: &[ScopeId],
        batch: &EventBatch,
    ) -> Result<(), RecordEventsError> {
        let mut transaction = self.pool().begin().await?;
        for event in new_events(&mut transaction, attempt, batch).await? {
            record(&mut transaction, attempt, build, readable, event).await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

async fn record(
    connection: &mut PgConnection,
    attempt: Uuid,
    build: i64,
    readable: &[ScopeId],
    event: &WorkerEvent,
) -> Result<(), RecordEventsError> {
    match event {
        WorkerEvent::CommitRead { title } => {
            query("UPDATE builds SET title = $2 WHERE id = $1 AND title IS NULL")
                .bind(build)
                .bind(first_line(title))
                .execute(connection)
                .await?;
        }
        WorkerEvent::CachesNamed { urls, public_keys } => {
            save_flake_caches(connection, build, urls, public_keys).await?;
        }
        WorkerEvent::Warned { warnings } => {
            save_warnings(connection, build, warnings).await?;
        }
        WorkerEvent::OutputFound {
            attribute,
            derivation,
        } => {
            let scopes: Vec<i64> = readable.iter().map(|scope| scope.0).collect();
            let saved = query(
                "INSERT INTO outputs (build_id, attribute, system, derivation_id)
                 SELECT $1, $2, system, id FROM derivations WHERE path::text = $3 AND EXISTS (
                     SELECT 1 FROM scope_derivations
                     WHERE derivation_id = id AND scope_id = ANY ($4))",
            )
            .bind(build)
            .bind(attribute)
            .bind(derivation.as_str())
            .bind(scopes)
            .execute(connection)
            .await?;
            if saved.rows_affected() == 0 {
                return Err(RecordEventsError::UnknownDerivation(derivation.clone()));
            }
        }
        WorkerEvent::OutputFailed { attribute, reason } => {
            save_unusable(connection, build, attribute, "failed", reason).await?;
        }
        WorkerEvent::OutputSkipped { attribute, reason } => {
            save_unusable(connection, build, attribute, "skipped", reason).await?;
        }
        WorkerEvent::Finished { error } => {
            query("UPDATE attempts SET state = 'finished', finished_at = now() WHERE id = $1")
                .bind(attempt)
                .execute(&mut *connection)
                .await?;
            query(
                "UPDATE builds SET reason = $2,
                     state = CASE WHEN $2 IS NULL THEN 'building' ELSE 'failed' END,
                     evaluated_at = CASE WHEN $2 IS NULL THEN now() END,
                     finished_at = CASE WHEN $2 IS NULL THEN NULL ELSE now() END
                 WHERE id = $1 AND state = 'evaluating'",
            )
            .bind(build)
            .bind(error)
            .execute(connection)
            .await?;
        }
    }
    Ok(())
}

async fn save_unusable(
    connection: &mut PgConnection,
    build: i64,
    attribute: &str,
    state: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    query("INSERT INTO outputs (build_id, attribute, state, reason) VALUES ($1, $2, $3, $4)")
        .bind(build)
        .bind(attribute)
        .bind(state)
        .bind(reason)
        .execute(connection)
        .await?;
    Ok(())
}
