use sqlx::{FromRow, query_as};

use crate::Database;

/// How many there are in one state, or of one kind.
pub type Count = (String, i64);

/// The builds of a repo that ended in the same state, and took about as long.
#[derive(Clone, Debug, PartialEq, FromRow)]
pub struct BuildTimes {
    pub repo: String,
    pub state: String,
    /// In seconds. The last one for each repo and state is infinite.
    pub up_to: f64,
    /// With all that were faster.
    pub builds: i64,
    /// What all of them took together, up to this bound.
    pub seconds: f64,
}

impl Database {
    /// The builds that have not ended, by state.
    pub async fn count_builds(&self) -> Result<Vec<Count>, sqlx::Error> {
        query_as(
            "SELECT state, count(id) FROM unnest('{queued,evaluating,building}'::text[]) AS state
             LEFT JOIN builds USING (state) GROUP BY state ORDER BY state",
        )
        .fetch_all(self.pool())
        .await
    }

    /// The steps that have not ended, by state.
    pub async fn count_steps(&self) -> Result<Vec<Count>, sqlx::Error> {
        query_as(
            "SELECT state, count(id) FROM unnest('{waiting,ready,running}'::text[]) AS state
             LEFT JOIN steps USING (state) GROUP BY state ORDER BY state",
        )
        .fetch_all(self.pool())
        .await
    }

    /// The pods that have not ended, by kind.
    pub async fn count_pods(&self) -> Result<Vec<Count>, sqlx::Error> {
        query_as(
            "SELECT kind, count(id) FROM (VALUES ('build', false), ('evaluation', true))
                 AS kinds (kind, evaluates)
             LEFT JOIN attempts ON finished_at IS NULL AND (step_id IS NULL) = evaluates
             GROUP BY kind ORDER BY kind",
        )
        .fetch_all(self.pool())
        .await
    }

    /// How many pods ever ended, by kind and state.
    pub async fn ended_pods(&self) -> Result<Vec<(String, String, i64)>, sqlx::Error> {
        query_as("SELECT kind, state, pods FROM ended_pods ORDER BY kind, state")
            .fetch_all(self.pool())
            .await
    }

    /// Has every bound for each repo and state, in order.
    pub async fn build_times(&self) -> Result<Vec<BuildTimes>, sqlx::Error> {
        query_as(
            "SELECT resource_name AS repo, state, bound AS up_to,
                 coalesce(sum(builds) FILTER (WHERE up_to <= bound), 0)::bigint AS builds,
                 coalesce(sum(seconds) FILTER (WHERE up_to <= bound), 0) AS seconds
             FROM build_times JOIN repos ON repos.id = repo_id
             CROSS JOIN unnest(build_time_bounds()) AS bound
             GROUP BY resource_name, state, bound ORDER BY resource_name, state, bound",
        )
        .fetch_all(self.pool())
        .await
    }
}
