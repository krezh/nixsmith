use std::time::Duration;

use sqlx::query;

use super::latest::with_latest;
use crate::Database;
use crate::scheduling_lock::lock_scheduling;

/// How many builds are deleted at once, while no other build can change.
const BATCH: i64 = 100;

impl Database {
    /// Deletes pushes that were given up, and old ones that nothing keeps.
    pub async fn delete_old_pushes(&self, max_age: Duration) -> Result<(), sqlx::Error> {
        query(
            "DELETE FROM pushes
             WHERE (completed_at IS NULL AND created_at < now() - interval '7 days')
                 OR (completed_at < now() - make_interval(secs => $1)
                     AND NOT EXISTS (SELECT 1 FROM roots WHERE push_id = pushes.id))",
        )
        .bind(max_age.as_secs_f64())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Deletes builds that ended long ago. The one that a branch is at stays, and so do those with
    /// its latest results. A build also stays until its logs are deleted. Returns how many.
    pub async fn delete_old_builds(&self, max_age: Duration) -> Result<u64, sqlx::Error> {
        let mut total = 0;
        loop {
            let mut transaction = self.pool().begin().await?;
            lock_scheduling(&mut transaction).await?;
            let deleted = query(with_latest!(
                "DELETE FROM builds WHERE id IN (
                     SELECT id FROM builds
                     WHERE finished_at < now() - make_interval(secs => $1)
                         AND NOT EXISTS (SELECT 1 FROM build_refs
                             WHERE build_id = builds.id AND is_current)
                         AND NOT EXISTS (SELECT 1 FROM latest
                             WHERE builds.id IN (newest_id, latest.build_id))
                         AND NOT EXISTS (SELECT 1 FROM attempts JOIN logs ON attempt_id = attempts.id
                             WHERE evaluated_build_id = builds.id)
                         AND NOT EXISTS (SELECT 1 FROM build_steps
                             JOIN attempts USING (step_id) JOIN logs ON attempt_id = attempts.id
                             WHERE build_steps.build_id = builds.id)
                     LIMIT $2)"
            ))
            .bind(max_age.as_secs_f64())
            .bind(BATCH)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
            query(
                "DELETE FROM steps WHERE finished_at IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM build_steps WHERE step_id = steps.id)",
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            total += deleted;
            if deleted == 0 {
                return Ok(total);
            }
        }
    }

    /// Deletes answers of upstream caches that are too old to be used, and the caches that no
    /// flake has named for a while.
    pub async fn delete_old_answers(&self) -> Result<(), sqlx::Error> {
        query("DELETE FROM flake_caches WHERE named_at < now() - interval '7 days'")
            .execute(self.pool())
            .await?;
        query("DELETE FROM upstream_paths WHERE checked_at < now() - interval '1 day'")
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
