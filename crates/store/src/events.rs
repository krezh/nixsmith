use nixsmith_core::{EventBatch, StorePath};
use sqlx::{PgConnection, query, query_scalar};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum RecordEventsError {
    #[error("the events after number {0} are missing")]
    Gap(u64),
    #[error("the derivation {0} was not uploaded")]
    UnknownDerivation(StorePath),
    #[error("{0} is not part of this step")]
    NotInStep(StorePath),
    #[error("not every output of {0} was uploaded")]
    MissingOutputs(StorePath),
    #[error("the step has derivations that are not finished")]
    Unfinished,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

/// Notes that the attempt is alive, and returns the events that were not recorded before.
/// Nothing if the attempt has ended.
pub(crate) async fn new_events<'a, E>(
    connection: &mut PgConnection,
    attempt: Uuid,
    batch: &'a EventBatch<E>,
) -> Result<&'a [E], RecordEventsError> {
    // Waits if the same attempt sends two requests at once.
    let last: Option<i64> = query_scalar(
        "UPDATE attempts SET heartbeat_at = now(), state = 'running'
         WHERE id = $1 AND finished_at IS NULL RETURNING last_event",
    )
    .bind(attempt)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(last) = last.map(i64::cast_unsigned) else {
        return Ok(&[]);
    };
    if batch.first > last + 1 {
        return Err(RecordEventsError::Gap(last));
    }
    let known = usize::try_from(last + 1 - batch.first).unwrap_or(usize::MAX);
    let new = batch.events.get(known..).unwrap_or_default();
    query("UPDATE attempts SET last_event = last_event + $2 WHERE id = $1")
        .bind(attempt)
        .bind(i64::try_from(new.len()).unwrap_or(i64::MAX))
        .execute(connection)
        .await?;
    Ok(new)
}
