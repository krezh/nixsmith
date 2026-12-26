use sqlx::query;

use crate::Database;
use crate::scheduling_lock::lock_scheduling;

/// Whether a row in `scopes` belongs to a pull request that is closed and no longer built.
macro_rules! is_closed {
    () => {
        "(pull_request IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM build_refs
                 WHERE build_refs.repo_id = scopes.repo_id AND kind = 'pull_request'
                     AND build_refs.name = pull_request::text AND is_current)
             AND NOT EXISTS (SELECT 1 FROM builds
                 WHERE scope_id = scopes.id AND finished_at IS NULL))"
    };
}

pub(super) use is_closed;

impl Database {
    /// Forgets which recipes closed pull requests had, and everything about those whose builds and
    /// results are gone. If one is opened again, its flake is evaluated again.
    pub async fn forget_closed_pull_requests(&self) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        // No build can start until the end of the transaction.
        lock_scheduling(&mut transaction).await?;
        query(concat!(
            "DELETE FROM scope_derivations USING scopes
             WHERE scopes.id = scope_id AND ",
            is_closed!()
        ))
        .execute(&mut *transaction)
        .await?;
        query(concat!(
            "DELETE FROM scopes WHERE ",
            is_closed!(),
            " AND NOT EXISTS (SELECT 1 FROM builds WHERE scope_id = scopes.id)
              AND NOT EXISTS (SELECT 1 FROM cache_paths WHERE scope_id = scopes.id)"
        ))
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }
}
