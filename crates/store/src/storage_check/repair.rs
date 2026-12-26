use nixsmith_core::{CacheName, StorePath};
use sqlx::{PgConnection, query, query_as, query_scalar};
use uuid::Uuid;

use crate::build_actions::{RunningPods, end_build, retry};
use crate::cache_paths::parse;
use crate::scheduling_lock::lock_scheduling;
use crate::{BundleId, ChunkId, Database, LogKey};

/// Files that the database counts on and that are not in S3.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LostFiles {
    pub chunks: Vec<ChunkId>,
    pub bundles: Vec<BundleId>,
    pub logs: Vec<LogKey>,
}

/// A path that someone pushed. Nixsmith may not be able to build it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostPush {
    pub cache: CacheName,
    pub path: StorePath,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repaired {
    /// How many paths were taken out of the caches.
    pub paths: usize,
    pub pushes: Vec<LostPush>,
    /// Builds that start again.
    pub builds: Vec<i64>,
}

impl Database {
    /// The ids of the stored paths that need one of the chunks for their own contents.
    pub async fn paths_with_chunks(&self, chunks: &[ChunkId]) -> Result<Vec<i64>, sqlx::Error> {
        query_scalar(
            "SELECT path_info.id FROM path_info JOIN cache_paths USING (scope_id, path)
             WHERE object_id IN (SELECT object_id FROM object_chunks WHERE chunk_id = ANY ($1))",
        )
        .bind(chunk_ids(chunks))
        .fetch_all(self.pool())
        .await
    }

    /// Forgets the lost files, and takes the paths that need them out of the caches, together with
    /// the given `broken` ones. The newest builds of branches and open pull requests start again if
    /// they need one of these paths, and so does every build that has not ended.
    ///
    /// All of it happens or nothing, so that the next check finds what is left to do.
    pub async fn forget_lost_files(
        &self,
        lost: &LostFiles,
        broken: &[i64],
    ) -> Result<Repaired, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        lock_scheduling(&mut transaction).await?;
        let mut repaired = Repaired::default();
        let removed = remove_paths(&mut transaction, &lost.chunks, broken).await?;
        repaired.paths = removed.len();
        forget_bundles(&mut transaction, &lost.bundles).await?;
        forget_logs(&mut transaction, &lost.logs).await?;
        if !lost.chunks.is_empty() || !lost.bundles.is_empty() {
            // Caches of this server can be upstreams of each other.
            query("DELETE FROM upstream_paths")
                .execute(&mut *transaction)
                .await?;
            repaired.builds = build_again(&mut transaction, &removed).await?;
        }
        for path in removed.into_iter().filter(|path| path.is_pushed) {
            repaired.pushes.push(LostPush {
                cache: CacheName(path.cache),
                path: parse(&path.path)?,
            });
        }
        transaction.commit().await?;
        Ok(repaired)
    }
}

struct RemovedPath {
    cache: String,
    path: String,
    is_pushed: bool,
}

async fn remove_paths(
    connection: &mut PgConnection,
    lost: &[ChunkId],
    broken: &[i64],
) -> Result<Vec<RemovedPath>, sqlx::Error> {
    // Without those that clean-up deleted since the check began.
    let chunks: Vec<Uuid> = query_scalar(
        "SELECT id FROM chunks WHERE id = ANY ($1) AND state = 'ready' ORDER BY id FOR UPDATE",
    )
    .bind(chunk_ids(lost))
    .fetch_all(&mut *connection)
    .await?;
    let objects: Vec<Uuid> = query_scalar(
        "SELECT id FROM objects
         WHERE id IN (SELECT object_id FROM object_chunks WHERE chunk_id = ANY ($1))
         ORDER BY id FOR UPDATE",
    )
    .bind(&chunks)
    .fetch_all(&mut *connection)
    .await?;
    let removed: Vec<(String, String, bool)> = query_as(
        "DELETE FROM cache_paths USING path_info, scopes, caches
         WHERE cache_paths.scope_id = path_info.scope_id AND cache_paths.path = path_info.path
             AND scopes.id = cache_paths.scope_id AND caches.id = scopes.cache_id
             AND (path_info.id = ANY ($1) OR object_id = ANY ($2))
         RETURNING caches.name, cache_paths.path::text, added_by_kind <> 'attempt'",
    )
    .bind(broken)
    .bind(&objects)
    .fetch_all(&mut *connection)
    .await?;
    query("DELETE FROM objects WHERE id = ANY ($1)")
        .bind(objects)
        .execute(&mut *connection)
        .await?;
    query("DELETE FROM chunks WHERE id = ANY ($1)")
        .bind(chunks)
        .execute(connection)
        .await?;
    let removed = removed.into_iter();
    let removed = removed.map(|(cache, path, is_pushed)| RemovedPath {
        cache,
        path,
        is_pushed,
    });
    Ok(removed.collect())
}

async fn forget_bundles(
    connection: &mut PgConnection,
    bundles: &[BundleId],
) -> Result<(), sqlx::Error> {
    let bundles: Vec<Uuid> = bundles.iter().map(|bundle| bundle.0).collect();
    query("UPDATE scope_derivations SET bundle_id = NULL WHERE bundle_id = ANY ($1)")
        .bind(&bundles)
        .execute(&mut *connection)
        .await?;
    query("DELETE FROM derivation_bundles WHERE id = ANY ($1)")
        .bind(bundles)
        .execute(connection)
        .await?;
    Ok(())
}

async fn forget_logs(connection: &mut PgConnection, logs: &[LogKey]) -> Result<(), sqlx::Error> {
    let keys: Vec<&str> = logs.iter().map(|key| key.0.as_str()).collect();
    query("DELETE FROM logs WHERE object_key = ANY ($1)")
        .bind(keys)
        .execute(connection)
        .await?;
    Ok(())
}

/// Every flake is evaluated again, because that also uploads the sources and `.drv` files that are
/// lost.
async fn build_again(
    connection: &mut PgConnection,
    removed: &[RemovedPath],
) -> Result<Vec<i64>, sqlx::Error> {
    let mut builds: Vec<i64> =
        query_scalar("SELECT id FROM builds WHERE finished_at IS NULL ORDER BY id")
            .fetch_all(&mut *connection)
            .await?;
    // First all of them, since they share steps.
    for build in &builds {
        let reason = "Files that it needs are lost";
        end_build(connection, *build, "cancelled", reason, RunningPods::Stop).await?;
    }
    let paths: Vec<&str> = removed.iter().map(|path| path.path.as_str()).collect();
    let current: Vec<i64> = query_scalar(
        "SELECT DISTINCT builds.id
         FROM build_refs
         JOIN builds ON builds.id = build_id
         JOIN repos ON repos.id = build_refs.repo_id
         JOIN outputs ON outputs.build_id = builds.id
         JOIN derivation_outputs USING (derivation_id)
         WHERE is_current AND inactive_since IS NULL AND outputs.state = 'succeeded'
             AND builds.state IN ('succeeded', 'failed')
             AND derivation_outputs.path = ANY ($1)
             AND NOT EXISTS (SELECT 1 FROM cache_paths
                 WHERE cache_paths.scope_id = builds.scope_id
                     AND cache_paths.path = derivation_outputs.path)
         ORDER BY builds.id",
    )
    .bind(paths)
    .fetch_all(&mut *connection)
    .await?;
    builds.extend(current);
    for build in &builds {
        retry(connection, *build, &["succeeded", "failed", "cancelled"]).await?;
    }
    query("UPDATE builds SET state = 'queued' WHERE id = ANY ($1) AND state = 'building'")
        .bind(&builds)
        .execute(connection)
        .await?;
    Ok(builds)
}

fn chunk_ids(chunks: &[ChunkId]) -> Vec<Uuid> {
    chunks.iter().map(|chunk| chunk.0).collect()
}
