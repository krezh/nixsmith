use std::collections::{BTreeSet, HashMap, HashSet};

use nixsmith_core::{Derivation, InputHash, StorePath};
use sqlx::{PgConnection, Row, query, query_as, query_scalar};

use crate::cache_paths::parse;
use crate::{Database, ScopeId};

/// A row in `derivations`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DerivationId(pub(crate) i64);

/// A derivation whose own path and output paths were checked.
#[derive(Clone, Debug)]
pub struct NewDerivation {
    pub path: StorePath,
    pub derivation: Derivation,
    pub input_hash: InputHash,
}

/// A derivation in the dependency graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    pub id: DerivationId,
    pub path: StorePath,
    pub outputs: HashMap<String, StorePath>,
    /// The derivations it needs, and which of their outputs.
    pub inputs: Vec<(DerivationId, Vec<String>)>,
    pub sources: Vec<StorePath>,
    pub system: String,
    pub required_features: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveDerivationsError {
    #[error("{0} has to be uploaded before what needs it")]
    MissingInput(StorePath),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

impl Database {
    /// Those of the derivations that none of the scopes has. The others stay until the evaluation
    /// that asks has ended.
    pub async fn missing_derivations(
        &self,
        scopes: &[ScopeId],
        paths: &[StorePath],
    ) -> Result<Vec<StorePath>, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        keep_derivations(&mut connection, paths).await?;
        let known = known(&mut connection, scopes, paths).await?;
        let mut missing = paths.to_vec();
        missing.retain(|path| !known.contains_key(path));
        Ok(missing)
    }

    /// What stands for these derivations in the hash of one that needs them. Those that no scope
    /// has are left out.
    pub async fn input_hashes(
        &self,
        scopes: &[ScopeId],
        paths: &[StorePath],
    ) -> Result<HashMap<StorePath, InputHash>, sqlx::Error> {
        let scopes: Vec<i64> = scopes.iter().map(|scope| scope.0).collect();
        let rows: Vec<(String, String, bool)> = query_as(
            "SELECT path::text, input_hash, is_fixed FROM derivations
             WHERE path::text = ANY ($1) AND input_hash IS NOT NULL AND EXISTS (
                 SELECT 1 FROM scope_derivations WHERE derivation_id = id AND scope_id = ANY ($2))",
        )
        .bind(texts(paths))
        .bind(scopes)
        .fetch_all(self.pool())
        .await?;
        let hashes = rows.into_iter().map(|(path, hash, is_fixed)| {
            let hash = hash.parse().map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            Ok((parse(&path)?, InputHash { hash, is_fixed }))
        });
        hashes.collect()
    }

    /// Adds derivations to a scope. What they need has to be among them, or in a readable scope.
    pub async fn save_derivations(
        &self,
        scope: ScopeId,
        readable: &[ScopeId],
        new: &[NewDerivation],
    ) -> Result<(), SaveDerivationsError> {
        // In a fixed order, so that two uploads of the same derivations cannot block each other.
        let mut new: Vec<&NewDerivation> = new.iter().collect();
        new.sort_by_key(|new| &new.path);
        new.dedup_by_key(|new| &new.path);

        let paths: Vec<StorePath> = new.iter().map(|new| new.path.clone()).collect();
        let mut transaction = self.pool().begin().await?;
        keep_derivations(&mut transaction, &paths).await?;
        let inserted = insert(&mut transaction, &new).await?;
        let mut ids = ids(&mut transaction, &paths).await?;
        let inputs: BTreeSet<&StorePath> = new
            .iter()
            .flat_map(|n| n.derivation.inputs.keys())
            .collect();
        let others: Vec<StorePath> = inputs
            .into_iter()
            .filter(|path| !ids.contains_key(*path))
            .cloned()
            .collect();
        let known = known(&mut transaction, readable, &others).await?;
        if let Some(missing) = others.iter().find(|path| !known.contains_key(path)) {
            return Err(SaveDerivationsError::MissingInput(missing.clone()));
        }
        ids.extend(known);

        new.retain(|new| inserted.contains(&new.path));
        insert_outputs(&mut transaction, &new, &ids).await?;
        insert_inputs(&mut transaction, &new, &ids).await?;
        let added: Vec<i64> = paths.iter().map(|path| ids[path].0).collect();
        query(
            "INSERT INTO scope_derivations (scope_id, derivation_id)
             SELECT $1, unnest($2::bigint[]) ON CONFLICT DO NOTHING",
        )
        .bind(scope.0)
        .bind(added)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// The derivations with what they need directly.
    pub async fn graph_nodes(&self, ids: &[DerivationId]) -> Result<Vec<GraphNode>, sqlx::Error> {
        let ids: Vec<i64> = ids.iter().map(|id| id.0).collect();
        let rows = query(
            "SELECT id, path::text, sources, system, required_features FROM derivations
             WHERE id = ANY ($1)",
        )
        .bind(&ids)
        .fetch_all(self.pool())
        .await?;
        let mut nodes = HashMap::new();
        for row in rows {
            let id: i64 = row.try_get("id")?;
            let sources: Vec<String> = row.try_get("sources")?;
            let node = GraphNode {
                id: DerivationId(id),
                path: parse(row.try_get("path")?)?,
                outputs: HashMap::new(),
                inputs: Vec::new(),
                sources: sources.iter().map(|s| parse(s)).collect::<Result<_, _>>()?,
                system: row.try_get("system")?,
                required_features: row.try_get("required_features")?,
            };
            nodes.insert(id, node);
        }
        let outputs: Vec<(i64, String, String)> = query_as(
            "SELECT derivation_id, name, path::text FROM derivation_outputs
             WHERE derivation_id = ANY ($1)",
        )
        .bind(&ids)
        .fetch_all(self.pool())
        .await?;
        for (id, name, path) in outputs {
            if let Some(node) = nodes.get_mut(&id) {
                node.outputs.insert(name, parse(&path)?);
            }
        }
        let inputs: Vec<(i64, i64, Vec<String>)> = query_as(
            "SELECT derivation_id, input_id, outputs FROM derivation_inputs
             WHERE derivation_id = ANY ($1)",
        )
        .bind(&ids)
        .fetch_all(self.pool())
        .await?;
        for (id, input, names) in inputs {
            if let Some(node) = nodes.get_mut(&id) {
                node.inputs.push((DerivationId(input), names));
            }
        }
        Ok(nodes.into_values().collect())
    }

    /// The derivations of a build's outputs that are not skipped and did not fail.
    pub async fn wanted_derivations(&self, build: i64) -> Result<Vec<DerivationId>, sqlx::Error> {
        let ids: Vec<i64> = query_scalar(
            "SELECT DISTINCT derivation_id FROM outputs
             WHERE build_id = $1 AND derivation_id IS NOT NULL AND state = 'waiting'",
        )
        .bind(build)
        .fetch_all(self.pool())
        .await?;
        Ok(ids.into_iter().map(DerivationId).collect())
    }
}

type Ids = HashMap<StorePath, DerivationId>;

/// Keeps clean-up from deleting them. Has to happen before looking which ones exist. One that is
/// being deleted just now is gone afterwards.
async fn keep_derivations(
    connection: &mut PgConnection,
    paths: &[StorePath],
) -> Result<(), sqlx::Error> {
    query(
        "WITH old AS (
             SELECT id FROM derivations
             WHERE path::text = ANY ($1) AND last_needed_at < now() - interval '1 hour'
             ORDER BY id FOR UPDATE)
         UPDATE derivations SET last_needed_at = now() FROM old WHERE derivations.id = old.id",
    )
    .bind(texts(paths))
    .execute(connection)
    .await?;
    Ok(())
}

/// The derivations that at least one of the scopes has.
async fn known(
    connection: &mut PgConnection,
    scopes: &[ScopeId],
    paths: &[StorePath],
) -> Result<Ids, sqlx::Error> {
    let scopes: Vec<i64> = scopes.iter().map(|scope| scope.0).collect();
    let rows = query_as(
        "SELECT path::text, id FROM derivations WHERE path::text = ANY ($1) AND EXISTS (
             SELECT 1 FROM scope_derivations WHERE derivation_id = id AND scope_id = ANY ($2))",
    )
    .bind(texts(paths))
    .bind(scopes)
    .fetch_all(connection)
    .await?;
    by_path(&rows)
}

async fn ids(connection: &mut PgConnection, paths: &[StorePath]) -> Result<Ids, sqlx::Error> {
    let rows = query_as("SELECT path::text, id FROM derivations WHERE path::text = ANY ($1)")
        .bind(texts(paths))
        .fetch_all(connection)
        .await?;
    by_path(&rows)
}

fn by_path(rows: &[(String, i64)]) -> Result<Ids, sqlx::Error> {
    let ids = rows
        .iter()
        .map(|(path, id)| Ok((parse(path)?, DerivationId(*id))));
    ids.collect()
}

fn texts(paths: &[StorePath]) -> Vec<&str> {
    paths.iter().map(StorePath::as_str).collect()
}

/// Returns those that no scope had before.
async fn insert(
    connection: &mut PgConnection,
    new: &[&NewDerivation],
) -> Result<HashSet<StorePath>, sqlx::Error> {
    let column = |text: fn(&NewDerivation) -> String| -> Vec<String> {
        new.iter().map(|new| text(new)).collect()
    };
    let is_fixed: Vec<bool> = new.iter().map(|new| new.input_hash.is_fixed).collect();
    // Neither store paths nor the names of features contain spaces.
    let inserted: Vec<String> = query_scalar(
        "INSERT INTO derivations
             (path, name, system, required_features, sources, input_hash, is_fixed)
         SELECT path, name, system, string_to_array(features, ' '), string_to_array(sources, ' '),
             input_hash, is_fixed
         FROM unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::text[],
                 $7::boolean[])
             AS new (path, name, system, features, sources, input_hash, is_fixed)
         ON CONFLICT (path) DO NOTHING RETURNING path::text",
    )
    .bind(column(|new| new.path.to_string()))
    .bind(column(|new| {
        let name = new.path.name();
        name.strip_suffix(".drv").unwrap_or(name).into()
    }))
    .bind(column(|new| new.derivation.system.clone()))
    .bind(column(|new| {
        let features: Vec<&str> = new
            .derivation
            .required_features
            .iter()
            .map(|f| &**f)
            .collect();
        features.join(" ")
    }))
    .bind(column(|new| {
        let sources: Vec<&str> = new
            .derivation
            .sources
            .iter()
            .map(StorePath::as_str)
            .collect();
        sources.join(" ")
    }))
    .bind(column(|new| new.input_hash.hash.to_string()))
    .bind(is_fixed)
    .fetch_all(connection)
    .await?;
    inserted.iter().map(|path| parse(path)).collect()
}

async fn insert_outputs(
    connection: &mut PgConnection,
    new: &[&NewDerivation],
    ids: &Ids,
) -> Result<(), sqlx::Error> {
    let (mut owners, mut names, mut paths, mut hashes) = (vec![], vec![], vec![], vec![]);
    for new in new {
        for (name, output) in &new.derivation.outputs {
            owners.push(ids[&new.path].0);
            names.push(name.as_str());
            paths.push(output.path.as_str());
            hashes.push(output.fixed_hash.as_deref());
        }
    }
    query(
        "INSERT INTO derivation_outputs (derivation_id, name, path, fixed_hash)
         SELECT * FROM unnest($1::bigint[], $2::text[], $3::text[], $4::text[])",
    )
    .bind(owners)
    .bind(names)
    .bind(paths)
    .bind(hashes)
    .execute(connection)
    .await?;
    Ok(())
}

async fn insert_inputs(
    connection: &mut PgConnection,
    new: &[&NewDerivation],
    ids: &Ids,
) -> Result<(), sqlx::Error> {
    let (mut owners, mut inputs, mut names) = (vec![], vec![], vec![]);
    for new in new {
        for (input, outputs) in &new.derivation.inputs {
            owners.push(ids[&new.path].0);
            inputs.push(ids[input].0);
            let outputs: Vec<&str> = outputs.iter().map(String::as_str).collect();
            names.push(outputs.join(" "));
        }
    }
    query(
        "INSERT INTO derivation_inputs (derivation_id, input_id, outputs)
         SELECT owner, input, string_to_array(names, ' ')
         FROM unnest($1::bigint[], $2::bigint[], $3::text[]) AS new (owner, input, names)",
    )
    .bind(owners)
    .bind(inputs)
    .bind(names)
    .execute(connection)
    .await?;
    Ok(())
}
