use nixsmith_cache::NarInfo;
use nixsmith_core::{NewPath, UploadedNar};
use nixsmith_store::Work;
use reqwest::{RequestBuilder, Response, StatusCode};
use sqlx::query_scalar;
use uuid::Uuid;

use super::{Server, compress, nar_info_of, new_path};

/// Acts as a pod.
pub struct Pod<'a> {
    pub server: &'a Server,
    pub attempt: Uuid,
    pub token: String,
}

impl<'a> Pod<'a> {
    pub async fn start(server: &'a Server, work: Work) -> Self {
        let (attempt, token) = server.database.start_attempt(work).await.unwrap().unwrap();
        Self {
            server,
            attempt,
            token: token.expose().into(),
        }
    }

    /// A pod that builds one path, for a trusted build or for a pull request.
    pub async fn builder(
        server: &'a Server,
        cache: &str,
        pull_request: Option<i64>,
        output: &str,
    ) -> Self {
        let scope = scope(server, cache, pull_request).await;
        let step = query_scalar(
            "WITH derivation AS (
                 INSERT INTO derivations (path, name, system)
                 VALUES ($2 || '.drv', 'test', 'x86_64-linux')
                 ON CONFLICT (path) DO UPDATE SET name = 'test' RETURNING id
             ), output AS (
                 INSERT INTO derivation_outputs (derivation_id, name, path)
                 SELECT id, 'out', $2 FROM derivation ON CONFLICT DO NOTHING
             ), step AS (
                 INSERT INTO steps (scope_id, kind, state) VALUES ($1, 'output', 'ready') RETURNING id
             )
             SELECT id FROM step",
        )
        .bind(scope)
        .bind(output)
        .fetch_one(&server.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO step_derivations (step_id, scope_id, derivation_id)
             SELECT $1, $2, id FROM derivations WHERE path = $3 || '.drv'",
        )
        .bind(step)
        .bind(scope)
        .bind(output)
        .execute(&server.pool)
        .await
        .unwrap();
        Self::start(server, Work::Step(step)).await
    }

    pub async fn evaluator(server: &'a Server, cache: &str, pull_request: Option<i64>) -> Self {
        let scope = scope(server, cache, pull_request).await;
        let build = query_scalar(
            "INSERT INTO builds (repo_id, scope_id, commit_id)
             SELECT repos.id, scopes.id, repeat('a', 40)
             FROM scopes JOIN repos USING (cache_id) WHERE scopes.id = $1 RETURNING id",
        )
        .bind(scope)
        .fetch_one(&server.pool)
        .await
        .unwrap();
        Self::start(server, Work::Evaluation(build)).await
    }

    pub fn url(&self, path: &str) -> String {
        let root = self.server.url.strip_suffix("/cache").unwrap();
        format!("{root}/worker/v1/{path}")
    }

    pub fn get(&self, path: &str) -> RequestBuilder {
        let request = self.server.http.get(self.url(&format!("cache/{path}")));
        // As Nix sends it, from a netrc file.
        request.basic_auth("pod", Some(&self.token))
    }

    pub async fn sees(&self, path: &str) -> bool {
        let response = self.get(&nar_info_of(path)).send().await.unwrap();
        match response.status() {
            StatusCode::OK => true,
            StatusCode::NOT_FOUND => false,
            status => panic!("{status}"),
        }
    }

    pub async fn nar_info(&self, path: &str) -> (NarInfo, String) {
        let response = self.get(&nar_info_of(path)).send().await.unwrap();
        let text = response.text().await.unwrap();
        let url = text.lines().find_map(|line| line.strip_prefix("URL: "));
        (text.parse().unwrap(), url.unwrap().into())
    }

    pub async fn upload(&self, contents: &[u8]) -> UploadedNar {
        let request = self.server.http.put(self.url("upload/nar"));
        let request = request.bearer_auth(&self.token);
        let response = request.body(compress(contents).await).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&response.bytes().await.unwrap()).unwrap()
    }

    pub async fn publish(&self, path: &str, new: &NewPath) -> Response {
        let request = self
            .server
            .http
            .put(self.url(&format!("upload/paths/{path}")));
        request
            .bearer_auth(&self.token)
            .header("content-type", "application/json")
            .body(serde_json::to_vec(new).unwrap())
            .send()
            .await
            .unwrap()
    }

    pub async fn add(&self, path: &str, contents: &[u8], references: &[&str]) -> StatusCode {
        let uploaded = self.upload(contents).await;
        let new = new_path(&uploaded, references);
        self.publish(path, &new).await.status()
    }
}

/// The id of a scope, which is made with its repo if needed.
async fn scope(server: &Server, cache: &str, pull_request: Option<i64>) -> i64 {
    sqlx::query(
        "INSERT INTO repos (resource_name, git_host, owner, name, cache_id, public_read)
         SELECT name, 'git', 'owner', name, id, false FROM caches ON CONFLICT DO NOTHING",
    )
    .execute(&server.pool)
    .await
    .unwrap();
    query_scalar(
        "INSERT INTO scopes (cache_id, repo_id, pull_request)
         SELECT caches.id, CASE WHEN $2::bigint IS NOT NULL THEN repos.id END, $2
         FROM caches JOIN repos ON repos.cache_id = caches.id WHERE caches.name = $1
         ON CONFLICT (cache_id, repo_id, pull_request)
         DO UPDATE SET cache_id = excluded.cache_id RETURNING id",
    )
    .bind(cache)
    .bind(pull_request)
    .fetch_one(&server.pool)
    .await
    .unwrap()
}
