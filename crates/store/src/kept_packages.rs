use nixsmith_core::{ObjectId, PathInfo};
use sqlx::postgres::PgRow;
use sqlx::{Row, query};
use uuid::Uuid;

use crate::Database;
use crate::cache_paths::{parse, sorted};

/// What an upstream cache says about a package that it signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPackage {
    /// Its address and the keys it has to sign with.
    pub upstream: String,
    pub info: PathInfo,
    pub signatures: Vec<String>,
    /// Where it has the NAR.
    pub file_url: String,
    pub compression: String,
}

/// A package of an upstream cache that someone asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptPackage {
    pub id: Uuid,
    pub package: NewPackage,
    /// The NAR and its size as stored in S3. Nothing until it is downloaded.
    pub file: Option<(ObjectId, u64)>,
}

const COLUMNS: &str = "kept_packages.id, upstream, path::text, kept_packages.nar_hash,
    kept_packages.nar_size, refs, ca, signatures, file_url, compression, object_id, file_size,
    kept_packages.last_needed_at < now() - interval '1 hour' AS is_old";

impl Database {
    /// The package with this hash in each of the upstream caches, as far as it is known. Notes
    /// that they are used.
    pub async fn find_kept_packages(
        &self,
        upstreams: &[String],
        hash: &str,
    ) -> Result<Vec<KeptPackage>, sqlx::Error> {
        let rows = query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM kept_packages LEFT JOIN objects ON objects.id = object_id
             WHERE left(path::text, 32) = $1 AND upstream = ANY ($2)"
        )))
        .bind(hash)
        .bind(upstreams)
        .fetch_all(self.pool())
        .await?;
        let mut old: Vec<Uuid> = Vec::new();
        for row in &rows {
            if row.try_get("is_old")? {
                old.push(row.try_get("id")?);
            }
        }
        if !old.is_empty() {
            query("UPDATE kept_packages SET last_needed_at = now() WHERE id = ANY ($1)")
                .bind(old)
                .execute(self.pool())
                .await?;
        }
        rows.iter().map(kept_package).collect()
    }

    /// Nothing if it is from another upstream cache than these.
    pub async fn kept_package(
        &self,
        upstreams: &[String],
        id: Uuid,
    ) -> Result<Option<KeptPackage>, sqlx::Error> {
        let row = query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM kept_packages LEFT JOIN objects ON objects.id = object_id
             WHERE kept_packages.id = $1 AND upstream = ANY ($2)"
        )))
        .bind(id)
        .bind(upstreams)
        .fetch_optional(self.pool())
        .await?;
        row.as_ref().map(kept_package).transpose()
    }

    /// Returns the id of the package, which may have been there already.
    pub async fn add_kept_package(&self, new: &NewPackage) -> Result<Uuid, sqlx::Error> {
        let info = &new.info;
        sqlx::query_scalar(
            "INSERT INTO kept_packages (upstream, path, nar_hash, nar_size, refs, ca, signatures,
                 file_url, compression)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (upstream, path) DO UPDATE SET last_needed_at = now()
             RETURNING id",
        )
        .bind(&new.upstream)
        .bind(info.path.as_str())
        .bind(info.nar_hash.to_string())
        .bind(info.nar_size.cast_signed())
        .bind(sorted(&info.references))
        .bind(&info.ca)
        .bind(&new.signatures)
        .bind(&new.file_url)
        .bind(&new.compression)
        .fetch_one(self.pool())
        .await
    }
}

fn kept_package(row: &PgRow) -> Result<KeptPackage, sqlx::Error> {
    let references: Vec<String> = row.try_get("refs")?;
    let references = references.iter().map(|path| parse(path));
    let object: Option<Uuid> = row.try_get("object_id")?;
    let size: Option<i64> = row.try_get("file_size")?;
    Ok(KeptPackage {
        id: row.try_get("id")?,
        package: NewPackage {
            upstream: row.try_get("upstream")?,
            info: PathInfo {
                path: parse(row.try_get("path")?)?,
                nar_hash: parse(row.try_get("nar_hash")?)?,
                nar_size: row.try_get::<i64, _>("nar_size")?.cast_unsigned(),
                references: references.collect::<Result<_, _>>()?,
                ca: row.try_get("ca")?,
            },
            signatures: row.try_get("signatures")?,
            file_url: row.try_get("file_url")?,
            compression: row.try_get("compression")?,
        },
        file: object.map(ObjectId).zip(size.map(i64::cast_unsigned)),
    })
}
