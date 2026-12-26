use std::collections::HashMap;

use nixsmith_core::views::{Activity, BuildBar, RepoProblem, RepoSummary};
use sqlx::{FromRow, PgConnection, query, query_as};

use super::BuildFilter;
use super::decode::{Unsigned, decode};
use crate::Database;

/// How many builds of the default branch are shown for each repo.
const HISTORY: i64 = 28;

#[derive(FromRow)]
struct Row {
    resource_name: String,
    owner: String,
    name: String,
    cache: String,
    public_read: bool,
    default_branch: Option<String>,
    problem: Option<String>,
    checked_at: Option<i64>,
}

impl Database {
    /// By name. What only the settings know is left empty.
    pub async fn list_repos(&self, only_public: bool) -> Result<Vec<RepoSummary>, sqlx::Error> {
        // All of it from the same moment, because a repo can become private meanwhile.
        let mut transaction = self.pool().begin().await?;
        query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await?;
        // Some git hosts have one webhook for all repos.
        let rows: Vec<Row> = query_as(
            "SELECT resource_name, owner, repos.name, caches.name AS cache, public_read,
                 default_branch, reason AS problem,
                 extract(epoch FROM checked_at)::bigint AS checked_at
             FROM repos JOIN caches ON caches.id = cache_id
             LEFT JOIN LATERAL (
                 SELECT reason, checked_at FROM webhooks
                 WHERE webhooks.git_host = repos.git_host AND state = 'failed'
                     AND (repo_id = repos.id OR repo_id IS NULL)
                 ORDER BY checked_at DESC LIMIT 1
             ) AS problem ON true
             WHERE repos.inactive_since IS NULL AND (public_read OR NOT $1)
             ORDER BY resource_name",
        )
        .bind(only_public)
        .fetch_all(&mut *transaction)
        .await?;
        let mut history = histories(&mut transaction).await?;
        let mut repos = Vec::new();
        for row in rows {
            let filter = BuildFilter {
                repo: Some(row.resource_name.clone()),
                ..BuildFilter::default()
            };
            let mut newest = filter.list(&mut transaction, 1).await?;
            let problem = row.problem.filter(|_| !only_public);
            repos.push(RepoSummary {
                history: history.remove(&row.resource_name).unwrap_or_default(),
                name: row.resource_name,
                owner: row.owner,
                repo: row.name,
                host: None,
                url: None,
                cache: row.cache,
                public: row.public_read,
                default_branch: row.default_branch,
                branches: None,
                problem: problem.map(|message| RepoProblem {
                    message,
                    checked_at: row.checked_at,
                }),
                newest: newest.builds.pop(),
            });
        }
        Ok(repos)
    }

    pub async fn activity(&self, max_pods: u64) -> Result<Activity, sqlx::Error> {
        let (pods, running, waiting): (i64, i64, i64) = query_as(
            "WITH active AS (
                 SELECT step_id, evaluated_build_id FROM attempts WHERE finished_at IS NULL
             ), working AS (
                 SELECT evaluated_build_id AS id FROM active
                 UNION SELECT build_id FROM active JOIN build_steps USING (step_id))
             SELECT (SELECT count(*) FROM active),
                 count(*) FILTER (WHERE id IN (SELECT id FROM working)),
                 count(*) FILTER (WHERE id NOT IN (
                     SELECT id FROM working WHERE id IS NOT NULL))
             FROM builds WHERE finished_at IS NULL",
        )
        .fetch_one(self.pool())
        .await?;
        Ok(Activity {
            pods: pods.unsigned(),
            max_pods,
            running_builds: running.unsigned(),
            waiting_builds: waiting.unsigned(),
        })
    }

    /// Nothing until the git host answered once.
    pub async fn default_branch(&self, repo: i64) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT default_branch FROM repos WHERE id = $1")
            .bind(repo)
            .fetch_one(self.pool())
            .await
    }

    /// As the git host says it.
    pub async fn save_default_branch(&self, repo: i64, branch: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE repos SET default_branch = $2
             WHERE id = $1 AND default_branch IS DISTINCT FROM $2",
        )
        .bind(repo)
        .bind(branch)
        .execute(self.pool())
        .await?;
        Ok(())
    }
}

async fn histories(
    connection: &mut PgConnection,
) -> Result<HashMap<String, Vec<BuildBar>>, sqlx::Error> {
    let rows: Vec<(String, i64, String, i64, Option<i64>)> = query_as(
        "SELECT resource_name, build.id, build.state,
             extract(epoch FROM coalesce(retried_at, created_at))::bigint,
             extract(epoch FROM finished_at)::bigint
         FROM repos CROSS JOIN LATERAL (
             SELECT builds.* FROM build_refs JOIN builds ON builds.id = build_id
             WHERE build_refs.repo_id = repos.id AND kind = 'branch'
                 AND build_refs.name = repos.default_branch
             ORDER BY build_id DESC LIMIT $1
         ) AS build
         WHERE inactive_since IS NULL ORDER BY build.id",
    )
    .bind(HISTORY)
    .fetch_all(connection)
    .await?;
    let mut histories: HashMap<String, Vec<BuildBar>> = HashMap::new();
    for (repo, id, state, started_at, finished_at) in rows {
        histories.entry(repo).or_default().push(BuildBar {
            id,
            state: decode(&state)?,
            started_at,
            finished_at,
        });
    }
    Ok(histories)
}
