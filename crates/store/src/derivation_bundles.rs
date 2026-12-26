use nixsmith_core::StorePath;
use sqlx::{query, query_scalar};
use uuid::Uuid;

use crate::{Database, DerivationId, ScopeId};

/// A file in S3 with `.drv` files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BundleId(pub Uuid);

impl Database {
    /// Those of the derivations whose `.drv` file is in no bundle that the scopes can read. The
    /// bundles of the others count as used.
    pub async fn without_bundle(
        &self,
        scopes: &[ScopeId],
        ids: &[DerivationId],
    ) -> Result<Vec<DerivationId>, sqlx::Error> {
        let scopes: Vec<i64> = scopes.iter().map(|scope| scope.0).collect();
        let ids: Vec<i64> = ids.iter().map(|id| id.0).collect();
        // Before looking, for the same reason as with paths.
        query(
            "WITH used AS (
                 SELECT id FROM derivation_bundles
                 WHERE last_needed_at < now() - interval '1 hour' AND id IN (
                     SELECT bundle_id FROM scope_derivations
                     WHERE scope_id = ANY ($1) AND derivation_id = ANY ($2))
                 ORDER BY id FOR UPDATE)
             UPDATE derivation_bundles SET last_needed_at = now()
             FROM used WHERE derivation_bundles.id = used.id",
        )
        .bind(&scopes)
        .bind(&ids)
        .execute(self.pool())
        .await?;
        let ids: Vec<i64> = query_scalar(
            "SELECT id FROM unnest($1::bigint[]) AS id WHERE NOT EXISTS (
                 SELECT 1 FROM scope_derivations
                 WHERE derivation_id = id AND scope_id = ANY ($2) AND bundle_id IS NOT NULL)",
        )
        .bind(ids)
        .bind(scopes)
        .fetch_all(self.pool())
        .await?;
        Ok(ids.into_iter().map(DerivationId).collect())
    }

    /// Called before anything is written to S3, so that clean-up can find unfinished uploads.
    pub async fn begin_bundle(&self) -> Result<BundleId, sqlx::Error> {
        query_scalar("INSERT INTO derivation_bundles DEFAULT VALUES RETURNING id")
            .fetch_one(self.pool())
            .await
            .map(BundleId)
    }

    /// Makes the scope use a bundle that is complete in S3.
    pub async fn finish_bundle(
        &self,
        scope: ScopeId,
        bundle: BundleId,
        paths: &[StorePath],
    ) -> Result<(), sqlx::Error> {
        let paths: Vec<&str> = paths.iter().map(StorePath::as_str).collect();
        // In a fixed order, so that two uploads cannot block each other.
        query(
            "INSERT INTO scope_derivations (scope_id, derivation_id, bundle_id)
             SELECT $1, id, $2 FROM derivations WHERE path::text = ANY ($3) ORDER BY id
             ON CONFLICT (scope_id, derivation_id) DO UPDATE SET bundle_id = excluded.bundle_id",
        )
        .bind(scope.0)
        .bind(bundle.0)
        .bind(paths)
        .execute(self.pool())
        .await?;
        Ok(())
    }
}
