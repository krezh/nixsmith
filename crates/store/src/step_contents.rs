use nixsmith_core::{StepDerivation, StorePath};
use sqlx::query_as;
use uuid::Uuid;

use crate::cache_paths::parse;
use crate::{BundleId, Database, ScopeId};

impl Database {
    /// What a pod for the step still has to build, without what cannot be built any more.
    pub async fn step_derivations(&self, step: i64) -> Result<Vec<StepDerivation>, sqlx::Error> {
        type Row = (String, Vec<String>, Vec<String>, Vec<String>, Vec<String>);
        let rows: Vec<Row> = query_as(
            "WITH unfinished AS (
                 SELECT derivation_id AS id FROM step_derivations
                 WHERE step_id = $1 AND state IN ('waiting', 'building'))
             SELECT path::text, sources,
                 ARRAY(SELECT path::text FROM derivation_outputs WHERE derivation_id = derivations.id),
                 ARRAY(SELECT output.path::text FROM derivation_inputs AS edge
                     JOIN derivation_outputs AS output
                         ON output.derivation_id = edge.input_id AND output.name = ANY (edge.outputs)
                     WHERE edge.derivation_id = derivations.id),
                 ARRAY(SELECT input.path::text FROM derivation_inputs AS edge
                     JOIN step_derivations AS other ON other.derivation_id = edge.input_id
                         AND other.step_id = $1 AND other.state IN ('waiting', 'building')
                     JOIN derivations AS input ON input.id = edge.input_id
                     WHERE edge.derivation_id = derivations.id)
             FROM derivations JOIN unfinished USING (id) ORDER BY derivations.id",
        )
        .bind(step)
        .fetch_all(self.pool())
        .await?;
        let all = |paths: &[String]| -> Result<Vec<StorePath>, sqlx::Error> {
            paths.iter().map(|path| parse(path)).collect()
        };
        rows.iter()
            .map(|(path, sources, outputs, inputs, after)| {
                Ok(StepDerivation {
                    derivation: parse(path)?,
                    after: all(after)?,
                    inputs: [all(sources)?, all(inputs)?].concat(),
                    outputs: all(outputs)?,
                })
            })
            .collect()
    }

    /// In which bundle the `.drv` file of each unfinished derivation is.
    pub async fn step_bundles(
        &self,
        step: i64,
        readable: &[ScopeId],
    ) -> Result<Vec<(BundleId, StorePath)>, sqlx::Error> {
        let scopes: Vec<i64> = readable.iter().map(|scope| scope.0).collect();
        // Preferring one bundle where possible means reading fewer files.
        let rows: Vec<(Uuid, String)> = query_as(
            "SELECT DISTINCT ON (derivations.id) bundle_id, path::text
             FROM step_derivations
             JOIN derivations ON derivations.id = derivation_id
             JOIN scope_derivations ON scope_derivations.derivation_id = derivations.id
             WHERE step_id = $1 AND state IN ('waiting', 'building')
                 AND scope_derivations.scope_id = ANY ($2) AND bundle_id IS NOT NULL
             ORDER BY derivations.id, bundle_id",
        )
        .bind(step)
        .bind(scopes)
        .fetch_all(self.pool())
        .await?;
        rows.iter()
            .map(|(bundle, path)| Ok((BundleId(*bundle), parse(path)?)))
            .collect()
    }
}
