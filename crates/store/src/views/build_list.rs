use std::collections::HashMap;

use nixsmith_core::views::{BuildPage, BuildRef, BuildState, BuildSummary, OutputCounts};
use sqlx::{FromRow, PgConnection, query_as};

use super::decode::{Unsigned, decode};
use crate::Database;

/// Which builds to list. The default is all of them.
#[derive(Clone, Debug, Default)]
pub struct BuildFilter {
    /// Leaves out everything that needs a login.
    pub only_public: bool,
    /// The name of the repo's resource.
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub pull_request: Option<i64>,
    pub states: Vec<BuildState>,
    /// Part of the title or a branch, the number of a pull request, or the start of a commit.
    pub search: Option<String>,
    /// Only builds older than this one.
    pub before: Option<i64>,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    repo: String,
    commit_id: String,
    title: Option<String>,
    started_by: Option<String>,
    state: String,
    reason: Option<String>,
    started_at: i64,
    finished_at: Option<i64>,
    total: i64,
    succeeded: i64,
    in_cache: i64,
    failed: i64,
    skipped: i64,
    warnings: i64,
}

impl Database {
    /// Newest first.
    pub async fn list_builds(
        &self,
        filter: &BuildFilter,
        limit: u16,
    ) -> Result<BuildPage, sqlx::Error> {
        let mut connection = self.pool().acquire().await?;
        filter.list(&mut connection, limit).await
    }

    /// Nothing if there is no such build, or if it needs a login.
    pub async fn build_summary(
        &self,
        build: i64,
        only_public: bool,
    ) -> Result<Option<BuildSummary>, sqlx::Error> {
        let filter = BuildFilter {
            only_public,
            before: build.checked_add(1),
            ..BuildFilter::default()
        };
        let mut page = self.list_builds(&filter, 1).await?;
        Ok(page.builds.pop().filter(|found| found.id == build))
    }
}

impl BuildFilter {
    pub(super) async fn list(
        &self,
        connection: &mut PgConnection,
        limit: u16,
    ) -> Result<BuildPage, sqlx::Error> {
        let rows: Vec<Row> = query_as(
            "SELECT builds.id, resource_name AS repo, commit_id, title, started_by, builds.state,
                 builds.reason,
                 extract(epoch FROM coalesce(retried_at, builds.created_at))::bigint AS started_at,
                 extract(epoch FROM finished_at)::bigint AS finished_at,
                 total, succeeded, in_cache, failed, skipped,
                 (SELECT count(*) FROM build_warnings WHERE build_id = builds.id) AS warnings
             FROM builds
             JOIN repos ON repos.id = builds.repo_id
             CROSS JOIN LATERAL (
                 SELECT count(*) AS total,
                     count(*) FILTER (WHERE state = 'succeeded') AS succeeded,
                     count(*) FILTER (WHERE state = 'succeeded' AND was_in_cache) AS in_cache,
                     count(*) FILTER (WHERE state IN ('failed', 'dependency_failed')) AS failed,
                     count(*) FILTER (WHERE state = 'skipped') AS skipped
                 FROM outputs WHERE build_id = builds.id
             ) AS counts
             WHERE inactive_since IS NULL AND (public_read OR NOT $1)
                 AND ($2::text IS NULL OR resource_name = $2)
                 AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM build_refs
                     WHERE build_id = builds.id AND kind = 'branch' AND build_refs.name = $3))
                 AND ($4::text IS NULL OR EXISTS (SELECT 1 FROM build_refs
                     WHERE build_id = builds.id AND kind = 'pull_request' AND build_refs.name = $4))
                 AND (cardinality($5::text[]) = 0 OR builds.state = ANY ($5))
                 AND ($6::text IS NULL OR starts_with(commit_id, lower($6))
                     OR strpos(lower(title), lower($6)) > 0
                     OR EXISTS (SELECT 1 FROM build_refs WHERE build_id = builds.id
                         AND CASE kind WHEN 'branch' THEN strpos(lower(name), lower($6)) > 0
                             ELSE name = ltrim($6, '#') END))
                 AND ($7::bigint IS NULL OR builds.id < $7)
             ORDER BY builds.id DESC LIMIT $8",
        )
        .bind(self.only_public)
        .bind(&self.repo)
        .bind(&self.branch)
        .bind(self.pull_request.map(|number| number.to_string()))
        .bind(state_names(&self.states))
        .bind(&self.search)
        .bind(self.before)
        .bind(i64::from(limit) + 1)
        .fetch_all(&mut *connection)
        .await?;
        let has_more = rows.len() > usize::from(limit);
        let rows = rows.into_iter().take(limit.into()).collect();
        let builds = summaries(connection, rows).await?;
        let next = builds.last().filter(|_| has_more).map(|build| build.id);
        Ok(BuildPage { builds, next })
    }
}

async fn summaries(
    connection: &mut PgConnection,
    rows: Vec<Row>,
) -> Result<Vec<BuildSummary>, sqlx::Error> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let found: Vec<(i64, String, String, Option<String>, bool)> = query_as(
        "SELECT build_id, kind, name, author, is_current FROM build_refs
         WHERE build_id = ANY ($1) ORDER BY is_current DESC, id",
    )
    .bind(ids)
    .fetch_all(connection)
    .await?;
    let mut refs: HashMap<i64, Vec<BuildRef>> = HashMap::new();
    for (build, kind, name, author, is_current) in found {
        refs.entry(build).or_default().push(BuildRef {
            kind: decode(&kind)?,
            name,
            author,
            is_current,
        });
    }
    rows.into_iter()
        .map(|row| {
            Ok(BuildSummary {
                id: row.id,
                repo: row.repo,
                commit: row.commit_id,
                title: row.title,
                refs: refs.remove(&row.id).unwrap_or_default(),
                started_by: row.started_by,
                state: decode(&row.state)?,
                reason: row.reason,
                started_at: row.started_at,
                finished_at: row.finished_at,
                outputs: OutputCounts {
                    total: row.total.unsigned(),
                    succeeded: row.succeeded.unsigned(),
                    in_cache: row.in_cache.unsigned(),
                    failed: row.failed.unsigned(),
                    skipped: row.skipped.unsigned(),
                },
                warnings: row.warnings.unsigned(),
            })
        })
        .collect()
}

fn state_names(states: &[BuildState]) -> Vec<&'static str> {
    let names = states.iter().map(|state| match state {
        BuildState::Queued => "queued",
        BuildState::Evaluating => "evaluating",
        BuildState::Building => "building",
        BuildState::Succeeded => "succeeded",
        BuildState::Failed => "failed",
        BuildState::Cancelled => "cancelled",
        BuildState::NotAllowed => "not_allowed",
    });
    names.collect()
}
