use nixsmith_core::{LOG_LIMIT, LogPart, StorePath};
use sqlx::{PgConnection, query, query_as, query_scalar};
use uuid::Uuid;

use crate::changes::CHANNEL;
use crate::{Database, DerivationId, Work};

/// Room for the note at the end of a log that was cut off.
const NOTE: u64 = 1024;
/// How many parts are read at once.
const PARTS: i64 = 16;
/// How many finished logs are listed at once.
const LOGS: i64 = 100;

/// SQL that says between its parts which log it is about, with the attempt as `$1` and the
/// derivation as `$2`. PostgreSQL uses its index for the whole condition only in these two forms.
macro_rules! of_log {
    ($id:expr, $first:literal $(, $next:literal)+) => {
        match $id.derivation {
            Some(_) => concat!($first $(, " attempt_id = $1 AND derivation_id = $2 ", $next)+),
            None => concat!(
                $first
                $(, " attempt_id = $1 AND derivation_id IS NULL AND $2::bigint IS NULL ", $next)+
            ),
        }
    };
}

/// The log of one derivation in one attempt. Without a derivation, that of an evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LogId {
    pub attempt: Uuid,
    pub derivation: Option<DerivationId>,
}

/// Where a log is in S3.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LogKey(pub(crate) String);

/// A log that is being written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningLog {
    /// Nothing for the log of an evaluation.
    pub derivation: Option<String>,
    pub id: LogId,
}

/// The newest log of a derivation or evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundLog {
    /// Nothing if no pod has started with it.
    pub id: Option<LogId>,
    /// Whether more lines may come, or a new log if the pod is lost.
    pub is_running: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum AddLogError {
    #[error("the part has too much text, or a character that cannot be stored")]
    Text,
    #[error("the log is not about something that this pod does")]
    NotInAttempt,
    #[error("the log before byte {0} is missing")]
    Gap(u64),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

impl Database {
    /// Parts that arrive again are ignored, and so is everything after the limit.
    pub async fn add_log(
        &self,
        attempt: Uuid,
        work: Work,
        part: &LogPart,
    ) -> Result<(), AddLogError> {
        if part.text.len() > LogPart::MAX || part.text.contains('\0') {
            return Err(AddLogError::Text);
        }
        let mut transaction = self.pool().begin().await?;
        // Also makes two parts of the same attempt wait for each other.
        let is_active = lock(&mut transaction, attempt).await?;
        if is_active != Some(true) {
            return Ok(());
        }
        let derivation = match (work, &part.derivation) {
            (Work::Evaluation(_), None) => None,
            (Work::Step(step), Some(path)) => {
                let id = query_scalar(
                    "SELECT derivation_id FROM step_derivations
                     JOIN derivations ON derivations.id = derivation_id
                     WHERE step_id = $1 AND path::text = $2",
                )
                .bind(step)
                .bind(path.as_str())
                .fetch_optional(&mut *transaction)
                .await?;
                Some(DerivationId(id.ok_or(AddLogError::NotInAttempt)?))
            }
            _ => return Err(AddLogError::NotInAttempt),
        };
        let id = LogId {
            attempt,
            derivation,
        };
        let end = end(&mut transaction, &id).await?;
        let is_too_long = part.start + part.text.len() as u64 > LOG_LIMIT + NOTE;
        if part.start < end || is_too_long || is_stored(&mut transaction, &id).await? {
            return Ok(());
        }
        if part.start > end {
            return Err(AddLogError::Gap(part.start));
        }
        query(
            "INSERT INTO log_chunks (attempt_id, derivation_id, position, lines)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(attempt)
        .bind(derivation.map(|id| id.0))
        .bind(part.start.cast_signed())
        .bind(&part.text)
        .execute(&mut *transaction)
        .await?;
        query("SELECT pg_notify($1, $2)")
            .bind(CHANNEL)
            .bind(attempt.to_string())
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Nothing if the build does not need the derivation. Without one, looks for the log of the
    /// evaluation.
    pub async fn find_log(
        &self,
        build: i64,
        derivation: Option<&StorePath>,
    ) -> Result<Option<FoundLog>, sqlx::Error> {
        type Row = (Option<Uuid>, Option<i64>, bool);
        let row: Option<Row> =
            match derivation {
                None => {
                    query_as(
                        "SELECT attempts.id, NULL::bigint, builds.state IN ('queued', 'evaluating')
                     FROM builds LEFT JOIN attempts ON evaluated_build_id = builds.id
                     WHERE builds.id = $1 ORDER BY attempts.created_at DESC LIMIT 1",
                    )
                    .bind(build)
                    .fetch_optional(self.pool())
                    .await?
                }
                // A new pod builds only what is missing, so earlier ones have the logs of the rest.
                Some(path) => query_as(
                    "SELECT attempts.id, step.derivation_id, step.state IN ('waiting', 'building')
                     FROM build_steps
                     JOIN step_derivations AS step USING (step_id)
                     JOIN build_derivations USING (build_id, derivation_id)
                     JOIN derivations ON derivations.id = step.derivation_id
                     LEFT JOIN attempts ON attempts.step_id = step.step_id
                     WHERE build_id = $1 AND path::text = $2
                     ORDER BY step.step_id DESC, (
                         EXISTS (SELECT 1 FROM logs WHERE attempt_id = attempts.id
                             AND logs.derivation_id = step.derivation_id)
                         OR EXISTS (SELECT 1 FROM log_chunks WHERE attempt_id = attempts.id
                             AND log_chunks.derivation_id = step.derivation_id)
                     ) DESC, attempts.created_at DESC LIMIT 1",
                )
                .bind(build)
                .bind(path.as_str())
                .fetch_optional(self.pool())
                .await?,
            };
        Ok(row.map(|(attempt, derivation, is_running)| FoundLog {
            id: attempt.map(|attempt| LogId {
                attempt,
                derivation: derivation.map(DerivationId),
            }),
            is_running,
        }))
    }

    /// The logs of everything that is being done for a build now.
    pub async fn running_logs(&self, build: i64) -> Result<Vec<RunningLog>, sqlx::Error> {
        let rows: Vec<(Option<String>, Uuid, Option<i64>)> = query_as(
            "SELECT path::text, attempts.id, step.derivation_id
             FROM build_steps
             JOIN step_derivations AS step USING (step_id)
             JOIN build_derivations USING (build_id, derivation_id)
             JOIN derivations ON derivations.id = step.derivation_id
             JOIN attempts ON attempts.step_id = step.step_id AND attempts.finished_at IS NULL
             WHERE build_id = $1 AND step.state = 'building'
             UNION ALL SELECT NULL, attempts.id, NULL
             FROM builds JOIN attempts ON evaluated_build_id = builds.id
             WHERE builds.id = $1 AND builds.state IN ('queued', 'evaluating')
                 AND attempts.finished_at IS NULL",
        )
        .bind(build)
        .fetch_all(self.pool())
        .await?;
        let logs = rows.into_iter().map(|(path, attempt, id)| RunningLog {
            derivation: path,
            id: LogId {
                attempt,
                derivation: id.map(DerivationId),
            },
        });
        Ok(logs.collect())
    }

    /// Where a line starts that has at least this many bytes after it. 0 for a shorter log, and for
    /// one that is in S3.
    pub async fn log_end(&self, id: &LogId, bytes: u64) -> Result<u64, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        let before = end(&mut connection, id).await?.saturating_sub(bytes);
        let start: Option<i64> = query_scalar(of_log!(
            id,
            "SELECT max(position) FROM log_chunks WHERE",
            "AND position <= $3"
        ))
        .bind(id.attempt)
        .bind(id.derivation.map(|id| id.0))
        .bind(before.cast_signed())
        .fetch_one(&mut *connection)
        .await?;
        Ok(start.unwrap_or_default().unsigned_abs())
    }

    /// The next piece of a log that is not in S3 yet, from this byte on. Empty if there is none.
    pub async fn log_text(&self, id: &LogId, from: u64) -> Result<String, sqlx::Error> {
        let parts: Vec<(i64, String)> = query_as(text_from(id))
            .bind(id.attempt)
            .bind(id.derivation.map(|id| id.0))
            .bind(from.cast_signed())
            .bind(PARTS)
            .fetch_all(self.pool())
            .await?;
        let first = parts
            .first()
            .map_or(from, |(start, _)| start.unsigned_abs());
        let mut text: String = parts.into_iter().map(|(_, lines)| lines).collect();
        let known = usize::try_from(from.saturating_sub(first)).unwrap_or(usize::MAX);
        text.drain(..text.ceil_char_boundary(known));
        Ok(text)
    }

    /// Where the log is, once it is in S3.
    pub async fn stored_log(&self, id: &LogId) -> Result<Option<LogKey>, sqlx::Error> {
        let key = query_scalar(
            "SELECT object_key FROM logs
             WHERE attempt_id = $1 AND derivation_id IS NOT DISTINCT FROM $2",
        )
        .bind(id.attempt)
        .bind(id.derivation.map(|id| id.0))
        .fetch_optional(self.pool())
        .await?;
        Ok(key.map(LogKey))
    }

    /// Logs that get no more lines and are not in S3 yet.
    pub async fn finished_logs(&self) -> Result<Vec<LogId>, sqlx::Error> {
        let rows: Vec<(Uuid, Option<i64>)> = query_as(
            "SELECT DISTINCT log.attempt_id, log.derivation_id
             FROM log_chunks AS log
             JOIN attempts ON attempts.id = log.attempt_id
             LEFT JOIN step_derivations AS step
                 ON step.step_id = attempts.step_id AND step.derivation_id = log.derivation_id
             WHERE attempts.finished_at IS NOT NULL OR step.finished_at IS NOT NULL
             LIMIT $1",
        )
        .bind(LOGS)
        .fetch_all(self.pool())
        .await?;
        let logs = rows.into_iter().map(|(attempt, derivation)| LogId {
            attempt,
            derivation: derivation.map(DerivationId),
        });
        Ok(logs.collect())
    }

    /// The place for a new file with a log. Every one is different, so that two replicas cannot
    /// write to the same file. Clean-up deletes the file if `move_log` does not take it in a day.
    pub async fn begin_log_file(&self, id: &LogId) -> Result<LogKey, sqlx::Error> {
        let key = query_scalar(
            "INSERT INTO log_uploads (object_key)
             VALUES ('logs/' || $1::text || '/' || gen_random_uuid() || '.zst') RETURNING object_key",
        )
        .bind(id.attempt.to_string())
        .fetch_one(self.pool())
        .await?;
        Ok(LogKey(key))
    }

    /// From now on the log is read from this file, where it has to be complete. Returns false if
    /// lines were added in the meantime. If another file already has the log, that one stays.
    pub async fn move_log(&self, id: &LogId, key: &LogKey, size: u64) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        if lock(&mut transaction, id.attempt).await?.is_none() {
            return Ok(true);
        }
        // Another replica may have moved it already.
        if is_stored(&mut transaction, id).await? {
            return Ok(true);
        }
        if end(&mut transaction, id).await? != size {
            return Ok(false);
        }
        let derivation = id.derivation.map(|id| id.0);
        let saved = query(
            "WITH taken AS (DELETE FROM log_uploads WHERE object_key = $3 RETURNING object_key)
             INSERT INTO logs (attempt_id, derivation_id, object_key, size)
             SELECT $1, $2, object_key, $4 FROM taken",
        )
        .bind(id.attempt)
        .bind(derivation)
        .bind(&key.0)
        .bind(size.cast_signed())
        .execute(&mut *transaction)
        .await?;
        if saved.rows_affected() == 0 {
            // Clean-up took the file.
            return Ok(false);
        }
        query(
            "DELETE FROM log_chunks
             WHERE attempt_id = $1 AND derivation_id IS NOT DISTINCT FROM $2",
        )
        .bind(id.attempt)
        .bind(derivation)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }
}

/// Starts with the part that has byte `$3`, without reading those before it.
fn text_from(id: &LogId) -> &'static str {
    of_log!(
        id,
        "SELECT position, lines FROM log_chunks WHERE",
        "AND position >= coalesce((SELECT max(position) FROM log_chunks WHERE",
        "AND position <= $3), 0) ORDER BY position LIMIT $4"
    )
}

/// Returns whether the attempt has not ended. Nothing if there is no such attempt.
async fn lock(connection: &mut PgConnection, attempt: Uuid) -> Result<Option<bool>, sqlx::Error> {
    query_scalar("SELECT finished_at IS NULL FROM attempts WHERE id = $1 FOR UPDATE")
        .bind(attempt)
        .fetch_optional(connection)
        .await
}

/// How many bytes of the log are in the database.
async fn end(connection: &mut PgConnection, id: &LogId) -> Result<u64, sqlx::Error> {
    let end: Option<i64> = query_scalar(of_log!(
        id,
        "SELECT position + octet_length(lines) FROM log_chunks WHERE",
        "ORDER BY position DESC LIMIT 1"
    ))
    .bind(id.attempt)
    .bind(id.derivation.map(|id| id.0))
    .fetch_optional(connection)
    .await?;
    Ok(end.unwrap_or_default().unsigned_abs())
}

async fn is_stored(connection: &mut PgConnection, id: &LogId) -> Result<bool, sqlx::Error> {
    query_scalar(
        "SELECT EXISTS (SELECT 1 FROM logs
             WHERE attempt_id = $1 AND derivation_id IS NOT DISTINCT FROM $2)",
    )
    .bind(id.attempt)
    .bind(id.derivation.map(|id| id.0))
    .fetch_one(connection)
    .await
}

#[cfg(test)]
#[path = "logs_test.rs"]
mod tests;
