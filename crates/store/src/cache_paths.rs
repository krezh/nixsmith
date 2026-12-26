use nixsmith_core::{NewPath, ObjectId, PathInfo, Sha256Hash, StorePath};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row, query, query_as};
use uuid::Uuid;

use crate::needed::mark_needed;
use crate::{Database, ScopeId};

/// Who added a path to a cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddedBy {
    Attempt(Uuid),
    User(String),
    PushToken(String),
}

impl AddedBy {
    /// As the database has them.
    pub(crate) fn kind_and_name(&self) -> (&'static str, String) {
        match self {
            Self::Attempt(id) => ("attempt", id.to_string()),
            Self::User(name) => ("user", name.clone()),
            Self::PushToken(name) => ("push_token", name.clone()),
        }
    }
}

/// A path that can be downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedPath {
    pub info: PathInfo,
    pub object: ObjectId,
    pub file_size: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum AddPathError {
    #[error("the attempt has ended")]
    AttemptEnded,
    #[error("the uploaded NAR does not exist")]
    UnknownObject,
    #[error("the uploaded file has the hash {nar_hash} and the size {nar_size}")]
    WrongContents { nar_hash: Sha256Hash, nar_size: u64 },
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

impl Database {
    /// Makes a path available. If the scope has it already, the first one stays.
    ///
    /// Does not check that the references are available.
    pub async fn add_path(
        &self,
        scope: ScopeId,
        path: &StorePath,
        new: &NewPath,
        added_by: &AddedBy,
    ) -> Result<(), AddPathError> {
        let mut transaction = self.pool().begin().await?;
        if let AddedBy::Attempt(attempt) = added_by {
            // Its token was valid when the request arrived, but checking the references can take
            // long. From here on, the attempt cannot end before the path is there.
            let active =
                query("SELECT FROM attempts WHERE id = $1 AND finished_at IS NULL FOR SHARE")
                    .bind(attempt)
                    .fetch_optional(&mut *transaction)
                    .await?;
            active.ok_or(AddPathError::AttemptEnded)?;
        }
        let object: Option<PgRow> = query(
            "UPDATE objects SET last_needed_at = now() WHERE id = $1
             RETURNING nar_hash, nar_size",
        )
        .bind(new.object.0)
        .fetch_optional(&mut *transaction)
        .await?;
        let object = object.ok_or(AddPathError::UnknownObject)?;
        let nar_hash = decode(&object, "nar_hash")?;
        let nar_size = size(&object, "nar_size")?;
        if (nar_hash, nar_size) != (new.nar_hash, new.nar_size) {
            return Err(AddPathError::WrongContents { nar_hash, nar_size });
        }

        let references = sorted(&new.references);
        // Also locks the row if it is there already. Only one of several simultaneous uploads of
        // the path gets past this, and clean-up cannot forget the path at this moment.
        query(
            "INSERT INTO path_info (scope_id, path, nar_size, refs) VALUES ($1, $2, $3, $4)
             ON CONFLICT (scope_id, path) DO UPDATE SET path = excluded.path",
        )
        .bind(scope.0)
        .bind(path.as_str())
        .bind(nar_size.cast_signed())
        .bind(&references)
        .execute(&mut *transaction)
        .await?;
        let (kind, name) = added_by.kind_and_name();
        let added = query(
            "INSERT INTO cache_paths (scope_id, path, object_id, ca, added_by_kind, added_by)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(scope.0)
        .bind(path.as_str())
        .bind(new.object.0)
        .bind(&new.ca)
        .bind(kind)
        .bind(name)
        .execute(&mut *transaction)
        .await?;
        if added.rows_affected() == 1 {
            // The path may have been there before with other contents.
            query(
                "UPDATE path_info SET nar_size = $3, refs = $4 WHERE scope_id = $1 AND path = $2",
            )
            .bind(scope.0)
            .bind(path.as_str())
            .bind(nar_size.cast_signed())
            .bind(&references)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Finds a path to download by the 32 characters before its name. Counts as a use.
    pub async fn find_path(
        &self,
        scope: ScopeId,
        hash: &str,
    ) -> Result<Option<CachedPath>, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        let found = look_up_path(&mut connection, scope, hash).await?;
        let Some((cached, true)) = found else {
            return Ok(found.map(|(cached, _)| cached));
        };
        use_object(&mut connection, cached.object).await?;
        let found = look_up_path(&mut connection, scope, hash).await?;
        Ok(found.map(|(cached, _)| cached))
    }

    /// The size of a file to download that belongs to a path in the scope. Counts as a use.
    pub async fn find_file(
        &self,
        scope: ScopeId,
        object: ObjectId,
    ) -> Result<Option<u64>, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        let mut found = look_up_file(&mut connection, scope, object).await?;
        if let Some((_, true)) = found {
            use_object(&mut connection, object).await?;
            found = look_up_file(&mut connection, scope, object).await?;
        }
        Ok(found.map(|(size, _)| size.cast_unsigned()))
    }

    /// Those of the paths that none of the scopes has. Clean-up leaves the others alone for long
    /// enough to use them.
    pub async fn missing_paths(
        &self,
        scopes: &[ScopeId],
        paths: &[StorePath],
    ) -> Result<Vec<StorePath>, sqlx::Error> {
        let scopes: Vec<i64> = scopes.iter().map(|scope| scope.0).collect();
        let paths: Vec<&str> = paths.iter().map(StorePath::as_str).collect();
        mark_needed(&mut *self.pool().acquire().await?, &scopes, &paths).await?;
        let missing: Vec<(String,)> = query_as(
            "SELECT wanted FROM unnest($2::text[]) AS wanted WHERE NOT EXISTS (
                 SELECT 1 FROM cache_paths WHERE scope_id = ANY ($1) AND path = wanted)",
        )
        .bind(scopes)
        .bind(paths)
        .fetch_all(self.pool())
        .await?;
        missing.iter().map(|(path,)| parse(path)).collect()
    }
}

/// Also returns whether its last use has to be noted.
async fn look_up_path(
    connection: &mut PgConnection,
    scope: ScopeId,
    hash: &str,
) -> Result<Option<(CachedPath, bool)>, sqlx::Error> {
    let row = query(
        "SELECT path, ca, refs, object_id, nar_hash, objects.nar_size, file_size, last_needed_at
             < now() - interval '1 hour' AS is_old
         FROM cache_paths
         JOIN path_info USING (scope_id, path)
         JOIN objects ON objects.id = object_id
         WHERE scope_id = $1 AND left(path::text, 32) = $2",
    )
    .bind(scope.0)
    .bind(hash)
    .fetch_optional(connection)
    .await?;
    row.map(|row| Ok((cached_path(&row)?, row.try_get("is_old")?)))
        .transpose()
}

/// The size, and whether its last use has to be noted.
async fn look_up_file(
    connection: &mut PgConnection,
    scope: ScopeId,
    object: ObjectId,
) -> Result<Option<(i64, bool)>, sqlx::Error> {
    query_as(
        "SELECT file_size, last_needed_at < now() - interval '1 hour' FROM objects WHERE id = $2
         AND EXISTS (SELECT 1 FROM cache_paths WHERE scope_id = $1 AND object_id = $2)",
    )
    .bind(scope.0)
    .bind(object.0)
    .fetch_optional(connection)
    .await
}

/// Clean-up may have the row now. Then this waits, and what was found before can be gone. Look
/// again after this.
async fn use_object(connection: &mut PgConnection, object: ObjectId) -> Result<(), sqlx::Error> {
    query("UPDATE objects SET last_needed_at = now() WHERE id = $1")
        .bind(object.0)
        .execute(connection)
        .await?;
    Ok(())
}

fn cached_path(row: &PgRow) -> Result<CachedPath, sqlx::Error> {
    let references: Vec<String> = row.try_get("refs")?;
    Ok(CachedPath {
        info: PathInfo {
            path: decode(row, "path")?,
            nar_hash: decode(row, "nar_hash")?,
            nar_size: size(row, "nar_size")?,
            references: references
                .iter()
                .map(|r| parse(r))
                .collect::<Result<_, _>>()?,
            ca: row.try_get("ca")?,
        },
        object: ObjectId(row.try_get("object_id")?),
        file_size: size(row, "file_size")?,
    })
}

pub(crate) fn sorted(references: &[StorePath]) -> Vec<String> {
    let mut references: Vec<String> = references.iter().map(StorePath::to_string).collect();
    references.sort_unstable();
    references.dedup();
    references
}

fn size(row: &PgRow, column: &str) -> Result<u64, sqlx::Error> {
    row.try_get(column).map(i64::cast_unsigned)
}

fn decode<T>(row: &PgRow, column: &str) -> Result<T, sqlx::Error>
where
    T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>,
{
    parse(row.try_get_unchecked(column)?)
}

pub(crate) fn parse<T>(text: &str) -> Result<T, sqlx::Error>
where
    T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>,
{
    text.parse()
        .map_err(|error| sqlx::Error::Decode(Box::new(error)))
}
