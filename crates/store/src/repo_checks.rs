use std::collections::HashMap;
use std::time::Duration;

use nixsmith_core::RepoSettings;
use sqlx::{query, query_as, query_scalar};

use crate::Database;

impl Database {
    /// Those of the repos that are saved, by the name of their resource. A resource that now has
    /// another repo is left out until that is saved too.
    pub async fn repo_ids(
        &self,
        repos: &[RepoSettings],
    ) -> Result<HashMap<String, i64>, sqlx::Error> {
        let column =
            |value: fn(&RepoSettings) -> &str| -> Vec<&str> { repos.iter().map(value).collect() };
        let rows: Vec<(String, i64)> = query_as(
            "SELECT resource_name, id FROM repos
             JOIN unnest($1::text[], $2::text[], $3::text[], $4::text[])
                 AS wanted (resource_name, git_host, owner, name)
                 USING (resource_name, git_host, owner, name)
             WHERE inactive_since IS NULL",
        )
        .bind(column(|repo| &repo.resource_name))
        .bind(column(|repo| &repo.git_host))
        .bind(column(|repo| &repo.owner))
        .bind(column(|repo| &repo.name))
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Defined repos whose webhook and branches should be compared with the git host now.
    pub async fn repos_to_check(&self) -> Result<Vec<i64>, sqlx::Error> {
        query_scalar("SELECT id FROM repos WHERE inactive_since IS NULL AND check_at <= now()")
            .fetch_all(self.pool())
            .await
    }

    /// How long until the next of these repos, or the webhook of a removed repo, is due.
    pub async fn next_repo_check(&self, repos: &[i64]) -> Result<Option<Duration>, sqlx::Error> {
        let seconds: Option<f64> = query_scalar(
            "SELECT extract(epoch FROM min(due) - now())::float8 FROM (
                 SELECT check_at AS due FROM repos WHERE inactive_since IS NULL AND id = ANY ($1)
                 UNION ALL
                 SELECT due FROM webhooks JOIN repos ON repos.id = repo_id, unnest(ARRAY[
                     CASE state WHEN 'failed' THEN checked_at + interval '1 minute' END,
                     inactive_since + interval '1 day'
                 ]) AS due
                 WHERE inactive_since IS NOT NULL AND num_nulls(host_id, host_url) = 0
                     AND due > now()
             ) AS checks",
        )
        .bind(repos)
        .fetch_one(self.pool())
        .await?;
        Ok(seconds.map(|seconds| Duration::from_secs_f64(seconds.max(0.0))))
    }

    /// Call this before the check, so that a request for another one meanwhile is not lost.
    pub async fn start_repo_check(&self, repo: i64, next: Duration) -> Result<(), sqlx::Error> {
        query("UPDATE repos SET check_at = now() + $2 * interval '1 second' WHERE id = $1")
            .bind(repo)
            .bind(next.as_secs_f64())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Checks the repo after this time, if it is not due earlier.
    pub async fn check_repo_in(&self, repo: i64, wait: Duration) -> Result<(), sqlx::Error> {
        query(
            "UPDATE repos SET check_at = least(check_at, now() + $2 * interval '1 second')
             WHERE id = $1",
        )
        .bind(repo)
        .bind(wait.as_secs_f64())
        .execute(self.pool())
        .await?;
        Ok(())
    }
}
