use sqlx::{query, query_scalar};

use crate::Database;

impl Database {
    /// Deletes derivations that neither a build in the history nor a running evaluation needs.
    ///
    /// What an evaluation found is only linked to its build at the end. Until then, it is safe
    /// because it was needed since the evaluation started.
    pub async fn delete_old_derivations(&self) -> Result<(), sqlx::Error> {
        // Read before looking at the builds, so that an evaluation that ends in between is in one
        // of them. As text, to compare exactly the same time later. `keep_derivations` can be an
        // hour late.
        let start: String = query_scalar(
            "SELECT (least(now(), min(created_at)) - interval '1 hour')::text FROM attempts
             WHERE evaluated_build_id IS NOT NULL AND finished_at IS NULL",
        )
        .fetch_one(self.pool())
        .await?;
        let unneeded: Vec<i64> = query_scalar(
            "WITH RECURSIVE needed (id) AS (
                 (SELECT derivation_id FROM outputs WHERE derivation_id IS NOT NULL
                  UNION SELECT derivation_id FROM step_derivations
                  UNION SELECT failed_dependency_id FROM step_derivations
                      WHERE failed_dependency_id IS NOT NULL
                  UNION SELECT id FROM derivations WHERE last_needed_at >= $1::timestamptz)
                 UNION
                 SELECT input_id FROM derivation_inputs JOIN needed ON derivation_id = needed.id)
             SELECT id FROM derivations WHERE NOT EXISTS (
                 SELECT 1 FROM needed WHERE needed.id = derivations.id)",
        )
        .bind(&start)
        .fetch_all(self.pool())
        .await?;
        if unneeded.is_empty() {
            return Ok(());
        }
        let mut transaction = self.pool().begin().await?;
        // From here on, an evaluation that needs one of them waits, and then it is not known.
        let locked: Vec<i64> = query_scalar(
            "SELECT id FROM derivations WHERE id = ANY ($1) AND last_needed_at < $2::timestamptz
             ORDER BY id FOR UPDATE",
        )
        .bind(&unneeded)
        .bind(&start)
        .fetch_all(&mut *transaction)
        .await?;
        // The others were needed since then, so what they need has to stay too.
        let old: Vec<i64> = query_scalar(
            "WITH RECURSIVE needed (id) AS (
                 SELECT id FROM unnest($1::bigint[]) AS id WHERE id <> ALL ($2)
                 UNION
                 SELECT input_id FROM derivation_inputs JOIN needed ON derivation_id = needed.id)
             SELECT id FROM unnest($2::bigint[]) AS locked (id) WHERE NOT EXISTS (
                 SELECT 1 FROM needed WHERE needed.id = locked.id)",
        )
        .bind(&unneeded)
        .bind(&locked)
        .fetch_all(&mut *transaction)
        .await?;
        // PostgreSQL checks each deleted row by itself, and refuses an input if the derivation that
        // needs it comes later in the same statement.
        query("DELETE FROM derivation_inputs WHERE derivation_id = ANY ($1)")
            .bind(&old)
            .execute(&mut *transaction)
            .await?;
        query("DELETE FROM derivations WHERE id = ANY ($1)")
            .bind(&old)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }
}
