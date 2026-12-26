use std::collections::HashSet;

use nixsmith_core::{PathInfo, StorePath};
use sqlx::{query, query_as};

use crate::Database;
use crate::cache_paths::{parse, sorted};

/// What an upstream cache said about a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpstreamAnswer {
    /// Its address and the keys it has to sign with.
    pub upstream: String,
    pub path: StorePath,
    pub is_present: bool,
}

impl Database {
    /// Answers that are recent enough: a day if present, an hour if missing.
    pub async fn upstream_answers(
        &self,
        upstreams: &[&str],
        paths: &[StorePath],
    ) -> Result<Vec<UpstreamAnswer>, sqlx::Error> {
        let paths: Vec<&str> = paths.iter().map(StorePath::as_str).collect();
        let rows: Vec<(String, String, bool)> = query_as(
            "SELECT upstream, path::text, is_present FROM upstream_paths
             WHERE upstream = ANY ($1) AND path::text = ANY ($2) AND checked_at > now()
                 - CASE WHEN is_present THEN interval '1 day' ELSE interval '1 hour' END",
        )
        .bind(upstreams)
        .bind(paths)
        .fetch_all(self.pool())
        .await?;
        rows.into_iter()
            .map(|(upstream, path, is_present)| {
                Ok(UpstreamAnswer {
                    upstream,
                    path: parse(&path)?,
                    is_present,
                })
            })
            .collect()
    }

    /// Paths from upstream caches whose size and references are stored. That says nothing about
    /// which upstream cache has them now.
    pub async fn known_upstream_paths(
        &self,
        paths: &[StorePath],
    ) -> Result<HashSet<StorePath>, sqlx::Error> {
        let paths: Vec<&str> = paths.iter().map(StorePath::as_str).collect();
        let rows: Vec<(String,)> = query_as(
            "SELECT path::text FROM path_info WHERE scope_id IS NULL AND path::text = ANY ($1)",
        )
        .bind(paths)
        .fetch_all(self.pool())
        .await?;
        rows.iter().map(|(path,)| parse(path)).collect()
    }

    /// Stores everything at once, so that a path is only known together with what it refers to.
    pub async fn save_upstream(
        &self,
        answers: &[UpstreamAnswer],
        infos: &[PathInfo],
    ) -> Result<(), sqlx::Error> {
        // In a fixed order, so that two servers saving the same paths cannot block each other.
        let mut answers: Vec<&UpstreamAnswer> = answers.iter().collect();
        answers.sort_by_key(|answer| (&answer.upstream, &answer.path));
        let mut infos: Vec<&PathInfo> = infos.iter().collect();
        infos.sort_by_key(|info| &info.path);

        let mut transaction = self.pool().begin().await?;
        for answer in answers {
            query(
                "INSERT INTO upstream_paths (upstream, path, is_present) VALUES ($1, $2, $3)
                 ON CONFLICT (upstream, path)
                 DO UPDATE SET is_present = excluded.is_present, checked_at = now()",
            )
            .bind(&answer.upstream)
            .bind(answer.path.as_str())
            .bind(answer.is_present)
            .execute(&mut *transaction)
            .await?;
        }
        for info in infos {
            query(
                "INSERT INTO path_info (path, nar_size, refs) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
            )
            .bind(info.path.as_str())
            .bind(info.nar_size.cast_signed())
            .bind(sorted(&info.references))
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await
    }
}
