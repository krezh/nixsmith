use nixsmith_core::{LogPart, StorePath};
use nixsmith_store::Work;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use sqlx::{PgPool, query, query_scalar};

use super::Server;
use super::pod::Pod;

pub const ALEX: &str = "alex-token";
pub const VISITOR: &str = "visitor-token";

/// The public repo `open` and the private repo `closed`, each with one build. Both need the step
/// with `shared`, and `closed` also has one with `secret`.
pub struct Site {
    pub server: Server,
    pub open: i64,
    pub closed: i64,
    pub shared_step: i64,
    pub secret_step: i64,
}

impl Site {
    pub async fn new(pool: PgPool) -> Self {
        let server = Server::start(pool).await;
        query("INSERT INTO scopes (cache_id) SELECT id FROM caches WHERE name = 'private'")
            .execute(&server.pool)
            .await
            .unwrap();
        for (token, name, may_act) in [(ALEX, "Alex", true), (VISITOR, "Robin", false)] {
            query(
                "INSERT INTO sessions (token_hash, subject, display_name, may_act, expires_at)
                 VALUES (sha256($1::bytea), $2, $2, $3, now() + interval '1 hour')",
            )
            .bind(token)
            .bind(name)
            .bind(may_act)
            .execute(&server.pool)
            .await
            .unwrap();
        }
        let open = build(&server, "open", true, 'a').await;
        let closed = build(&server, "closed", false, 'b').await;
        let shared_step = step(&server, "shared", "shared", &[open, closed]).await;
        let secret_step = step(&server, "output", "secret", &[closed]).await;
        query(
            "INSERT INTO step_inputs (step_id, input_id, from_step_id)
             SELECT $1, derivation_id, step_id FROM step_derivations WHERE step_id = $2",
        )
        .bind(secret_step)
        .bind(shared_step)
        .execute(&server.pool)
        .await
        .unwrap();
        Self {
            server,
            open,
            closed,
            shared_step,
            secret_step,
        }
    }

    pub fn request(&self, method: Method, path: &str, token: Option<&str>) -> RequestBuilder {
        let root = self.server.url.strip_suffix("/cache").unwrap();
        let request = self
            .server
            .http
            .request(method, format!("{root}/api/v1/{path}"));
        match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    pub fn get(&self, path: &str, token: Option<&str>) -> RequestBuilder {
        self.request(Method::GET, path, token)
    }

    pub async fn read<T: DeserializeOwned>(&self, path: &str, token: Option<&str>) -> T {
        let response = self.get(path, token).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
    }

    pub async fn status(&self, path: &str, token: Option<&str>) -> StatusCode {
        self.get(path, token).send().await.unwrap().status()
    }

    pub async fn pod(&self, step: i64) -> Pod<'_> {
        Pod::start(&self.server, Work::Step(step)).await
    }

    /// Ends a step as the scheduler does when a pod is done.
    pub async fn finish(&self, step: i64) {
        for statement in [
            "UPDATE step_derivations SET state = 'succeeded', finished_at = now()
             WHERE step_id = $1",
            "UPDATE steps SET state = 'finished', finished_at = now() WHERE id = $1",
            "UPDATE attempts SET state = 'finished', finished_at = now()
             WHERE step_id = $1 AND finished_at IS NULL",
        ] {
            query(statement)
                .bind(step)
                .execute(&self.server.pool)
                .await
                .unwrap();
        }
    }
}

impl Pod<'_> {
    pub async fn log(&self, name: &str, start: u64, text: &str) -> StatusCode {
        let part = LogPart {
            derivation: Some(recipe(name)),
            start,
            text: text.into(),
        };
        let request = self.server.http.post(self.url("log"));
        let request = request
            .bearer_auth(&self.token)
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&part).unwrap());
        request.send().await.unwrap().status()
    }
}

pub fn recipe(name: &str) -> StorePath {
    let hash = "0".repeat(32);
    format!("{hash}-{name}.drv").parse().unwrap()
}

async fn build(server: &Server, repo: &str, public: bool, commit: char) -> i64 {
    query_scalar(
        "WITH repo AS (
             INSERT INTO repos (resource_name, git_host, owner, name, cache_id, public_read,
                 default_branch)
             SELECT $1, 'git', 'owner', $1, id, $2, 'main' FROM caches WHERE name = 'private'
             RETURNING id
         )
         INSERT INTO builds (repo_id, scope_id, commit_id, state, title, evaluated_at)
         SELECT repo.id, scopes.id, repeat($3, 40), 'building', 'Work on ' || $1, now()
         FROM repo, scopes RETURNING id",
    )
    .bind(repo)
    .bind(public)
    .bind(commit.to_string())
    .fetch_one(&server.pool)
    .await
    .unwrap()
}

/// Also adds an output with the name of the derivation to each build.
async fn step(server: &Server, kind: &str, name: &str, builds: &[i64]) -> i64 {
    let path = recipe(name);
    let step = query_scalar(
        "INSERT INTO steps (scope_id, kind, state) SELECT id, $1, 'ready' FROM scopes RETURNING id",
    )
    .bind(kind)
    .fetch_one(&server.pool)
    .await
    .unwrap();
    for statement in [
        "INSERT INTO derivations (path, name, system) VALUES ($1, $2, 'x86_64-linux')",
        "INSERT INTO step_derivations (step_id, scope_id, derivation_id)
         SELECT $3, scopes.id, derivations.id FROM scopes, derivations
         WHERE path::text = $1 AND $2 <> ''",
        "INSERT INTO build_steps (build_id, step_id)
         SELECT build, $3 FROM unnest($4::bigint[]) AS build WHERE $1 <> $2",
        "INSERT INTO build_derivations (build_id, derivation_id)
         SELECT build, derivations.id
         FROM unnest($4::bigint[]) AS build, derivations WHERE path::text = $1",
        "INSERT INTO outputs (build_id, attribute, system, derivation_id)
         SELECT build, $2, 'x86_64-linux', derivations.id
         FROM unnest($4::bigint[]) AS build, derivations WHERE path::text = $1",
    ] {
        // Not every statement uses every value, so the types are given here.
        let statement = format!(
            "WITH given AS (SELECT $1::text, $2::text, $3::bigint, $4::bigint[]) {statement}"
        );
        query(sqlx::AssertSqlSafe(statement))
            .bind(path.as_str())
            .bind(name)
            .bind(step)
            .bind(builds)
            .execute(&server.pool)
            .await
            .unwrap();
    }
    step
}
