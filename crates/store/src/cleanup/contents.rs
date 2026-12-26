use std::collections::HashMap;

use futures::TryStreamExt;
use nixsmith_core::{CacheName, ObjectId};
use sqlx::{PgConnection, Row, query, query_as};

use super::closed::is_closed;
use super::latest::with_latest;
use crate::{Database, ScopeId};

/// The 32 characters before the name of a store path.
pub type PathHash = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub object: ObjectId,
    /// When compressed.
    pub size: u64,
    /// In microseconds since 1970.
    pub last_needed: i64,
}

/// A path whose size and references are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredPath {
    pub id: i64,
    /// Nothing if it comes from an upstream cache.
    pub scope: Option<ScopeId>,
    pub hash: PathHash,
    pub references: Vec<PathHash>,
    /// Nothing if it cannot be downloaded any more, or only from an upstream cache.
    pub file: Option<StoredFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeOwner {
    pub cache: CacheName,
    pub is_trusted: bool,
    /// Belongs to a pull request that is closed.
    pub is_closed: bool,
}

/// Every path in every cache, as it was at one moment.
#[derive(Clone, Debug, Default)]
pub struct StoredContents {
    /// In microseconds since 1970, by the clock of the database.
    pub now: i64,
    pub scopes: HashMap<ScopeId, ScopeOwner>,
    pub paths: Vec<StoredPath>,
    /// What has to stay, with everything it refers to.
    pub kept: Vec<(ScopeId, PathHash)>,
    /// What builds and pushes in the history are about, whether it still exists or not.
    pub remembered: Vec<(ScopeId, PathHash)>,
}

impl Database {
    pub async fn stored_contents(&self) -> Result<StoredContents, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        // So that all of the queries see the same moment.
        query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await?;
        let (now,): (i64,) =
            query_as("SELECT (extract(epoch FROM clock_timestamp()) * 1000000)::bigint")
                .fetch_one(&mut *transaction)
                .await?;
        let contents = StoredContents {
            now,
            scopes: scopes(&mut transaction).await?,
            paths: paths(&mut transaction).await?,
            kept: kept(&mut transaction).await?,
            remembered: remembered(&mut transaction).await?,
        };
        transaction.commit().await?;
        Ok(contents)
    }
}

async fn scopes(
    connection: &mut PgConnection,
) -> Result<HashMap<ScopeId, ScopeOwner>, sqlx::Error> {
    let rows: Vec<(i64, String, bool, bool)> = query_as(concat!(
        "SELECT scopes.id, name, repo_id IS NULL, ",
        is_closed!(),
        " FROM scopes JOIN caches ON caches.id = cache_id"
    ))
    .fetch_all(connection)
    .await?;
    let scopes = rows.into_iter().map(|(id, cache, is_trusted, is_closed)| {
        let owner = ScopeOwner {
            cache: CacheName(cache),
            is_trusted,
            is_closed,
        };
        (ScopeId(id), owner)
    });
    Ok(scopes.collect())
}

async fn paths(connection: &mut PgConnection) -> Result<Vec<StoredPath>, sqlx::Error> {
    // One at a time, since there can be hundreds of thousands.
    let mut rows = query(
        "SELECT path_info.id, path_info.scope_id, path_info.path::text, refs, object_id, file_size,
             (extract(epoch FROM last_needed_at) * 1000000)::bigint AS last_needed
         FROM path_info
         LEFT JOIN cache_paths ON cache_paths.scope_id = path_info.scope_id
             AND cache_paths.path = path_info.path
         LEFT JOIN objects ON objects.id = object_id",
    )
    .fetch(connection);
    let mut paths = Vec::new();
    while let Some(row) = rows.try_next().await? {
        let references: Vec<String> = row.try_get("refs")?;
        let object: Option<_> = row.try_get("object_id")?;
        let file = match object {
            None => None,
            Some(object) => Some(StoredFile {
                object: ObjectId(object),
                size: row.try_get::<i64, _>("file_size")?.cast_unsigned(),
                last_needed: row.try_get("last_needed")?,
            }),
        };
        paths.push(StoredPath {
            id: row.try_get("id")?,
            scope: row.try_get::<Option<i64>, _>("scope_id")?.map(ScopeId),
            hash: hash(row.try_get("path")?)?,
            references: references
                .iter()
                .map(|r| hash(r))
                .collect::<Result<_, _>>()?,
            file,
        });
    }
    Ok(paths)
}

/// The latest results of branches, whatever unfinished builds may use, the newest push of each
/// name, and everything of unfinished pushes.
async fn kept(connection: &mut PgConnection) -> Result<Vec<(ScopeId, PathHash)>, sqlx::Error> {
    let mut kept = Vec::new();
    for sql in [
        with_latest!(
            "SELECT DISTINCT scope_id, path::text
             FROM latest JOIN derivation_outputs USING (derivation_id)"
        ),
        "WITH RECURSIVE needed (scope_id, id) AS (
             SELECT scope_id, derivation_id FROM outputs JOIN builds ON builds.id = build_id
             WHERE finished_at IS NULL AND derivation_id IS NOT NULL
             UNION
             SELECT scope_id, input_id FROM derivation_inputs JOIN needed ON derivation_id = needed.id)
         SELECT scope_id, path::text FROM needed JOIN derivation_outputs ON derivation_id = id
         UNION
         SELECT scope_id, source FROM needed JOIN derivations USING (id), unnest(sources) AS source",
        "SELECT scope_id, path::text FROM roots
         UNION
         SELECT scopes.id, path::text FROM pushes
         JOIN push_paths ON push_id = pushes.id
         JOIN scopes ON scopes.cache_id = pushes.cache_id AND scopes.repo_id IS NULL
         WHERE completed_at IS NULL",
    ] {
        kept.extend(scoped_paths(connection, sql).await?);
    }
    Ok(kept)
}

async fn remembered(
    connection: &mut PgConnection,
) -> Result<Vec<(ScopeId, PathHash)>, sqlx::Error> {
    scoped_paths(
        connection,
        "SELECT scope_id, path::text FROM builds
         JOIN outputs ON build_id = builds.id
         JOIN derivation_outputs USING (derivation_id)
         UNION
         SELECT scopes.id, path::text FROM pushes
         JOIN push_paths ON push_id = pushes.id
         JOIN scopes ON scopes.cache_id = pushes.cache_id AND scopes.repo_id IS NULL",
    )
    .await
}

async fn scoped_paths(
    connection: &mut PgConnection,
    sql: &'static str,
) -> Result<Vec<(ScopeId, PathHash)>, sqlx::Error> {
    let mut rows = query_as::<_, (i64, String)>(sql).fetch(connection);
    let mut paths = Vec::new();
    while let Some((scope, path)) = rows.try_next().await? {
        paths.push((ScopeId(scope), hash(&path)?));
    }
    Ok(paths)
}

fn hash(path: &str) -> Result<PathHash, sqlx::Error> {
    let hash = path.as_bytes().first_chunk();
    hash.copied()
        .ok_or_else(|| sqlx::Error::Decode(format!("{path} is not a store path").into()))
}
