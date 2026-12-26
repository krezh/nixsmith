use std::collections::{BTreeMap, BTreeSet, HashMap};

use nixsmith_core::{CacheName, TrustLevel};
use sqlx::{PgConnection, query, query_as, query_scalar};

use crate::scheduling_lock::lock_scheduling;
use crate::{Database, DerivationId, ScopeId};

/// An evaluated build that is not divided into steps yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnplannedBuild {
    pub build: i64,
    pub scope: ScopeId,
    /// The Repository resource.
    pub repo: String,
    pub cache: CacheName,
    pub trust: TrustLevel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStep {
    /// `big`, `shared` or `output`.
    pub kind: &'static str,
    pub derivations: BTreeSet<DerivationId>,
}

/// How to build everything that a build needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewPlan {
    /// Outputs that a cache has.
    pub present: Vec<DerivationId>,
    /// Outputs that cannot be built, with the reason.
    pub skipped: Vec<(DerivationId, String)>,
    pub steps: Vec<NewStep>,
    /// Derivations to wait for in earlier steps.
    pub reused: BTreeSet<DerivationId>,
    /// What each new derivation needs directly, if no cache has it.
    pub inputs: BTreeMap<DerivationId, Vec<DerivationId>>,
}

/// Which unfinished step builds each derivation.
pub type Taken = HashMap<DerivationId, i64>;

impl Database {
    /// Oldest first.
    pub async fn unplanned_builds(&self) -> Result<Vec<UnplannedBuild>, sqlx::Error> {
        let rows: Vec<(i64, i64, String, String, bool)> = query_as(
            "SELECT builds.id, scopes.id, resource_name, caches.name, pull_request IS NULL
             FROM builds
             JOIN repos ON repos.id = builds.repo_id
             JOIN scopes ON scopes.id = builds.scope_id
             JOIN caches ON caches.id = scopes.cache_id
             WHERE state = 'building' AND planned_at IS NULL AND repos.inactive_since IS NULL
             ORDER BY builds.id",
        )
        .fetch_all(self.pool())
        .await?;
        let builds = rows
            .into_iter()
            .map(|(build, scope, repo, cache, trusted)| UnplannedBuild {
                build,
                scope: ScopeId(scope),
                repo,
                cache: CacheName(cache),
                trust: trust(trusted),
            });
        Ok(builds.collect())
    }

    /// Has to be read before the caches are asked what is missing. Otherwise something that is
    /// finished in between would be built again.
    pub async fn taken_derivations(&self, scope: ScopeId) -> Result<Taken, sqlx::Error> {
        let rows: Vec<(i64, i64)> = query_as(
            "SELECT derivation_id, step_id FROM step_derivations
             WHERE scope_id = $1 AND state IN ('waiting', 'building')",
        )
        .bind(scope.0)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(d, step)| (DerivationId(d), step))
            .collect())
    }

    /// Returns false if something changed in the meantime, so that a new plan is needed.
    pub async fn save_plan(
        &self,
        build: &UnplannedBuild,
        plan: &NewPlan,
        taken: &Taken,
    ) -> Result<bool, sqlx::Error> {
        // Slow for a whole system, so not while others wait for the lock.
        let needed: Vec<i64> = query_scalar(
            "WITH RECURSIVE needed (id) AS (
                 SELECT derivation_id FROM outputs
                 WHERE build_id = $1 AND derivation_id IS NOT NULL
                 UNION SELECT input_id FROM derivation_inputs JOIN needed ON derivation_id = id)
             SELECT id FROM needed",
        )
        .bind(build.build)
        .fetch_all(self.pool())
        .await?;
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let planned = query(
            "UPDATE builds SET planned_at = now()
             WHERE id = $1 AND state = 'building' AND planned_at IS NULL",
        )
        .bind(build.build)
        .execute(&mut *transaction)
        .await?;
        let mut reused: Vec<i64> = plan.reused.iter().map(|d| taken[d]).collect();
        reused.sort_unstable();
        reused.dedup();
        let cancelled: bool = query_scalar(
            "SELECT EXISTS (SELECT 1 FROM steps WHERE id = ANY ($1) AND state = 'cancelled')",
        )
        .bind(&reused)
        .fetch_one(&mut *transaction)
        .await?;
        if planned.rows_affected() == 0 || cancelled {
            return Ok(false);
        }

        save_outputs(&mut transaction, build.build, plan).await?;
        let mut ids = insert_steps(&mut transaction, build.scope, plan, taken).await?;
        ids.extend(reused);
        // With a reused step, the build also waits for everything that step waits for.
        query(
            "WITH RECURSIVE needed (id) AS (
                 SELECT unnest($2::bigint[])
                 UNION SELECT from_step_id FROM step_inputs JOIN needed ON step_id = needed.id)
             INSERT INTO build_steps (build_id, step_id) SELECT $1, id FROM needed
             ON CONFLICT DO NOTHING",
        )
        .bind(build.build)
        .bind(ids)
        .execute(&mut *transaction)
        .await?;
        // A reused step can have derivations of a private repo, which this build must not show.
        query(
            "INSERT INTO build_derivations (build_id, derivation_id)
             SELECT DISTINCT build_id, derivation_id FROM build_steps
             JOIN step_derivations USING (step_id)
             WHERE build_id = $1 AND derivation_id = ANY ($2)
             ON CONFLICT DO NOTHING",
        )
        .bind(build.build)
        .bind(&needed)
        .execute(&mut *transaction)
        .await?;
        query(
            "UPDATE builds SET derivations_in_caches = greatest(0, $2 - (
                 SELECT count(*) FROM build_derivations WHERE build_id = $1))
             WHERE id = $1",
        )
        .bind(build.build)
        .bind(i64::try_from(needed.len()).unwrap_or(i64::MAX))
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }
}

pub(crate) fn trust(is_trusted: bool) -> TrustLevel {
    if is_trusted {
        TrustLevel::Trusted
    } else {
        TrustLevel::Untrusted
    }
}

async fn save_outputs(
    connection: &mut PgConnection,
    build: i64,
    plan: &NewPlan,
) -> Result<(), sqlx::Error> {
    let present: Vec<i64> = plan.present.iter().map(|d| d.0).collect();
    query(
        // Before a retry, the build may have built it itself.
        "UPDATE outputs SET state = 'succeeded', was_in_cache = NOT EXISTS (
             SELECT 1 FROM build_steps JOIN step_derivations AS built USING (step_id)
             WHERE build_steps.build_id = $1 AND built.derivation_id = outputs.derivation_id
                 AND built.state = 'succeeded')
         WHERE build_id = $1 AND state = 'waiting' AND derivation_id = ANY ($2)",
    )
    .bind(build)
    .bind(present)
    .execute(&mut *connection)
    .await?;
    let skipped = plan
        .skipped
        .iter()
        .map(|(d, reason)| (d.0, reason.as_str()));
    let (derivations, reasons): (Vec<i64>, Vec<&str>) = skipped.unzip();
    query(
        "UPDATE outputs SET state = 'skipped', reason = skipped.reason
         FROM unnest($2::bigint[], $3::text[]) AS skipped (derivation_id, reason)
         WHERE build_id = $1 AND state = 'waiting'
             AND outputs.derivation_id = skipped.derivation_id",
    )
    .bind(build)
    .bind(derivations)
    .bind(reasons)
    .execute(connection)
    .await?;
    Ok(())
}

/// Returns their ids. The number of statements does not depend on how many steps there are, because
/// everyone else waits for the lock meanwhile.
async fn insert_steps(
    connection: &mut PgConnection,
    scope: ScopeId,
    plan: &NewPlan,
    taken: &Taken,
) -> Result<Vec<i64>, sqlx::Error> {
    let ids: Vec<i64> = query_scalar(
        "SELECT nextval(pg_get_serial_sequence('steps', 'id')) FROM generate_series(1, $1)",
    )
    .bind(i64::try_from(plan.steps.len()).unwrap_or(i64::MAX))
    .fetch_all(&mut *connection)
    .await?;
    let kinds: Vec<&str> = plan.steps.iter().map(|step| step.kind).collect();
    query(
        "INSERT INTO steps (id, scope_id, kind) OVERRIDING SYSTEM VALUE
         SELECT id, $1, kind FROM unnest($2::bigint[], $3::text[]) AS new (id, kind)",
    )
    .bind(scope.0)
    .bind(&ids)
    .bind(kinds)
    .execute(&mut *connection)
    .await?;

    let mut step_of = taken.clone();
    let (mut steps, mut derivations) = (Vec::new(), Vec::new());
    for (id, step) in ids.iter().zip(&plan.steps) {
        for derivation in &step.derivations {
            step_of.insert(*derivation, *id);
            steps.push(*id);
            derivations.push(derivation.0);
        }
    }
    query(
        "INSERT INTO step_derivations (step_id, scope_id, derivation_id)
         SELECT step, $1, derivation
         FROM unnest($2::bigint[], $3::bigint[]) AS new (step, derivation)",
    )
    .bind(scope.0)
    .bind(steps)
    .bind(derivations)
    .execute(&mut *connection)
    .await?;

    let (mut steps, mut inputs, mut from_steps) = (Vec::new(), Vec::new(), Vec::new());
    for (id, step) in ids.iter().zip(&plan.steps) {
        let needed = step.derivations.iter().filter_map(|d| plan.inputs.get(d));
        let needed: BTreeSet<DerivationId> = needed.flatten().copied().collect();
        for input in needed {
            if let Some(from) = step_of.get(&input).filter(|from| *from != id) {
                steps.push(*id);
                inputs.push(input.0);
                from_steps.push(*from);
            }
        }
    }
    query(
        "INSERT INTO step_inputs (step_id, input_id, from_step_id)
         SELECT * FROM unnest($1::bigint[], $2::bigint[], $3::bigint[])",
    )
    .bind(steps)
    .bind(inputs)
    .bind(from_steps)
    .execute(connection)
    .await?;
    Ok(ids)
}
