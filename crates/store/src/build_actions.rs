use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::Database;
use crate::scheduling_lock::lock_scheduling;
use crate::settle::settle;

/// What happens with pods that work only for a cancelled build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunningPods {
    Stop,
    /// Steps finish, since their results may be useful later. Evaluations always stop.
    Finish,
}

/// A build that no branch and no pull request needs any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupersededBuild {
    pub build: i64,
    /// Whether there is a newer commit. Otherwise the branch or pull request is gone.
    pub is_replaced: bool,
    /// Whether the rules do not allow a pull request with this commit any more.
    pub is_refused: bool,
    /// Those of a refused pull request stop, and those of a closed, untrusted one too, since
    /// nobody can use its results.
    pub pods: RunningPods,
}

/// How often a flake is evaluated in a row before the build fails.
const MAX_EVALUATIONS: i64 = 3;

impl Database {
    /// Does nothing if the build has ended. What another build needs goes on.
    pub async fn cancel_build(
        &self,
        build: i64,
        reason: &str,
        pods: RunningPods,
    ) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        end_build(&mut transaction, build, "cancelled", reason, pods).await?;
        transaction.commit().await
    }

    /// Unfinished builds of branches and pull requests that have all moved on. What someone
    /// started by hand goes on.
    pub async fn superseded_builds(&self) -> Result<Vec<SupersededBuild>, sqlx::Error> {
        superseded(&mut *self.pool().acquire().await?, None).await
    }

    /// Returns false and changes nothing if that is no longer true, because a branch or a pull
    /// request came back to it or someone started it.
    pub async fn cancel_superseded(
        &self,
        build: SupersededBuild,
        reason: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let current = superseded(&mut transaction, Some(build.build)).await?;
        if current != [build] {
            return Ok(false);
        }
        end_build(
            &mut transaction,
            build.build,
            "cancelled",
            reason,
            build.pods,
        )
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Builds again what failed or was cancelled. Returns false if there is nothing to retry.
    ///
    /// The flake is evaluated again only if that was not completed, or did not work for all its
    /// outputs.
    pub async fn retry_build(&self, build: i64, started_by: &str) -> Result<bool, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let retried = retry(&mut transaction, build, &["failed", "cancelled"]).await?;
        query("UPDATE builds SET started_by = $2 WHERE id = $1 AND $3")
            .bind(build)
            .bind(started_by)
            .bind(retried)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(retried)
    }

    /// For when a `.drv` file that has to be built is not stored any more. Returns false if that
    /// was tried too often, and then the build fails.
    pub async fn evaluate_again(&self, build: i64) -> Result<bool, sqlx::Error> {
        let evaluations: i64 = query_scalar(
            "SELECT count(*) FROM attempts JOIN builds ON builds.id = evaluated_build_id
             WHERE evaluated_build_id = $1 AND attempts.state = 'finished'
                 AND attempts.created_at > coalesce(retried_at, '-infinity')",
        )
        .bind(build)
        .fetch_one(self.pool())
        .await?;
        if evaluations >= MAX_EVALUATIONS {
            let reason = "The evaluation did not upload every .drv file that has to be built";
            self.fail_build(build, reason).await?;
            return Ok(false);
        }
        query("UPDATE builds SET state = 'queued' WHERE id = $1 AND state = 'building'")
            .bind(build)
            .execute(self.pool())
            .await?;
        Ok(true)
    }
}

/// All that nothing points to any more, or only the given one if that is true for it.
async fn superseded(
    connection: &mut PgConnection,
    build: Option<i64>,
) -> Result<Vec<SupersededBuild>, sqlx::Error> {
    let rows: Vec<(i64, bool, bool, bool)> = query_as(
        "SELECT builds.id, scopes.repo_id IS NULL, EXISTS (
             SELECT 1 FROM build_refs JOIN build_refs AS newer USING (repo_id, kind, name)
             WHERE build_refs.build_id = builds.id AND newer.is_current),
             EXISTS (
             SELECT 1 FROM build_refs JOIN build_refs AS newer USING (repo_id, kind, name)
                 JOIN builds AS refused ON refused.id = newer.build_id
             WHERE build_refs.build_id = builds.id AND newer.is_current
                 AND refused.commit_id = builds.commit_id AND refused.state = 'not_allowed')
         FROM builds JOIN scopes ON scopes.id = scope_id
         WHERE finished_at IS NULL AND started_by IS NULL
             AND ($1::bigint IS NULL OR builds.id = $1)
             AND EXISTS (SELECT 1 FROM build_refs WHERE build_id = builds.id)
             AND NOT EXISTS (SELECT 1 FROM build_refs WHERE build_id = builds.id AND is_current)",
    )
    .bind(build)
    .fetch_all(connection)
    .await?;
    let builds = rows.into_iter();
    let builds = builds.map(
        |(build, is_trusted, is_replaced, is_refused)| SupersededBuild {
            build,
            is_replaced,
            is_refused,
            pods: match !is_refused && (is_trusted || is_replaced) {
                true => RunningPods::Finish,
                false => RunningPods::Stop,
            },
        },
    );
    Ok(builds.collect())
}

/// Ends a build before its time. Does nothing if it has ended already. Needs the scheduling lock.
pub(crate) async fn end_build(
    connection: &mut PgConnection,
    build: i64,
    state: &str,
    reason: &str,
    pods: RunningPods,
) -> Result<(), sqlx::Error> {
    query(
        "UPDATE attempts SET state = 'cancelled', reason = $2, finished_at = now()
         WHERE evaluated_build_id = $1 AND finished_at IS NULL",
    )
    .bind(build)
    .bind(reason)
    .execute(&mut *connection)
    .await?;
    let ended = query(
        "UPDATE builds SET state = $3, reason = $2, finished_at = now()
         WHERE id = $1 AND finished_at IS NULL",
    )
    .bind(build)
    .bind(reason)
    .bind(state)
    .execute(&mut *connection)
    .await?;
    if ended.rows_affected() == 0 {
        return Ok(());
    }
    query(
        "UPDATE outputs SET state = 'cancelled'
         WHERE build_id = $1 AND state IN ('waiting', 'building')",
    )
    .bind(build)
    .execute(&mut *connection)
    .await?;
    if pods == RunningPods::Stop {
        // Without a pod they are cancelled below.
        query(
            "WITH unneeded AS (
                 UPDATE steps SET state = 'ready'
                 WHERE state = 'running'
                     AND id IN (SELECT step_id FROM build_steps WHERE build_id = $1)
                     AND NOT EXISTS (
                         SELECT 1 FROM build_steps JOIN builds ON builds.id = build_id
                         WHERE step_id = steps.id AND builds.finished_at IS NULL)
                 RETURNING id)
             UPDATE attempts SET state = 'cancelled', reason = $2, finished_at = now()
             FROM unneeded WHERE step_id = unneeded.id AND finished_at IS NULL",
        )
        .bind(build)
        .bind(reason)
        .execute(&mut *connection)
        .await?;
    }
    settle(connection).await
}

/// Whether clean-up may have removed results of the build, because no branch and no open pull
/// request is at it.
pub(crate) async fn may_lack_results(
    connection: &mut PgConnection,
    build: i64,
) -> Result<bool, sqlx::Error> {
    query_scalar("SELECT NOT EXISTS (SELECT 1 FROM build_refs WHERE build_id = $1 AND is_current)")
        .bind(build)
        .fetch_one(connection)
        .await
}

/// Queues the build again if it is in one of these states. Needs the scheduling lock.
pub(crate) async fn retry(
    connection: &mut PgConnection,
    build: i64,
    states: &[&str],
) -> Result<bool, sqlx::Error> {
    let retried = query(
        "UPDATE builds SET retried_at = now(), planned_at = NULL, finished_at = NULL,
                 reason = NULL, state = CASE WHEN evaluated_at IS NOT NULL AND NOT EXISTS (
                     SELECT 1 FROM outputs WHERE build_id = builds.id
                         AND derivation_id IS NULL AND outputs.state = 'failed'
                 ) THEN 'building' ELSE 'queued' END
             WHERE id = $1 AND state = ANY($2)",
    )
    .bind(build)
    .bind(states)
    .execute(&mut *connection)
    .await?;
    // Also those that succeeded, since clean-up may have removed their results. The new plan finds
    // the ones that are still there.
    query(
        "UPDATE outputs SET state = 'waiting', reason = NULL, was_in_cache = false
             WHERE build_id = $1 AND derivation_id IS NOT NULL
                 AND state IN ('succeeded', 'failed', 'dependency_failed', 'cancelled')
                 AND $2",
    )
    .bind(build)
    .bind(retried.rows_affected() == 1)
    .execute(&mut *connection)
    .await?;
    Ok(retried.rows_affected() == 1)
}
