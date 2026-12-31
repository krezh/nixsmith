use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use nixsmith_forge::{App, GitHost, GitHub};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::{TestHost, read_statuses};

/// Answers like GitHub does, as its API description says.
pub struct Server {
    github: Arc<Fake>,
    host: GitHub,
}

struct Fake {
    public_key: Vec<u8>,
    /// With their secrets.
    hooks: Mutex<Vec<Value>>,
    /// A permission that the app does not have.
    denied: Mutex<Option<&'static str>>,
    commits: Mutex<u32>,
    pull_requests: Mutex<Vec<Value>>,
    /// With their commits.
    statuses: Mutex<Vec<(String, Value)>>,
    /// What the next status gets instead of an answer.
    refusal: Mutex<Option<Refusal>>,
}

type Refusal = (StatusCode, Vec<(&'static str, String)>);

impl Server {
    pub async fn start() -> Self {
        let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = key.as_der().unwrap();
        let encoded = BASE64_STANDARD.encode(der.as_ref());
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{encoded}\n-----END PRIVATE KEY-----\n");
        let github = Arc::new(Fake {
            public_key: key.public_key().as_ref().to_vec(),
            hooks: Mutex::new(vec![json!({
                "id": 1, "name": "web", "active": true, "events": ["issues"],
                "config": {"url": "http://others", "content_type": "form"},
            })]),
            denied: Mutex::default(),
            commits: Mutex::new(1),
            pull_requests: Mutex::default(),
            statuses: Mutex::default(),
            refusal: Mutex::default(),
        });
        let as_app = Router::new()
            .route("/repos/{owner}/{repo}/installation", get(installation))
            .route("/app/installations/7/access_tokens", post(token))
            .route_layer(from_fn_with_state(github.clone(), require_app));
        let as_installation = Router::new()
            .route("/repos/{owner}/{repo}", get(repo))
            .route("/repos/{owner}/{repo}/hooks", get(hooks).post(create_hook))
            .route(
                "/repos/{owner}/{repo}/hooks/{id}",
                patch(change_hook).delete(delete_hook),
            )
            .route("/repos/{owner}/{repo}/branches", get(branches))
            .route("/repos/{owner}/{repo}/commits/{reference}", get(one_commit))
            .route("/repos/{owner}/{repo}/compare/{commits}", get(compare))
            .route("/repos/{owner}/{repo}/statuses/{commit}", post(set_status))
            .route("/repos/{owner}/{repo}/pulls", get(pull_requests))
            .route("/repos/{owner}/{repo}/pulls/{number}", get(pull_request))
            .route(
                "/repos/{owner}/{repo}/collaborators/{user}/permission",
                get(permission),
            );
        let router = Router::new()
            .nest("/api/v3", as_app.merge(as_installation))
            .with_state(github.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let app = App::new("42", &pem).unwrap();
        Self {
            github,
            host: GitHub::new(&url, Some(app)).unwrap(),
        }
    }

    /// Takes a permission away from the app.
    pub fn deny(&self, permission: &'static str) {
        *self.github.denied.lock().unwrap() = Some(permission);
    }

    pub fn webhook_events(&self, address: &str) -> Vec<String> {
        let hooks = self.github.hooks.lock().unwrap();
        let hook = hooks.iter().find(|hook| hook["config"]["url"] == address);
        serde_json::from_value(hook.unwrap()["events"].clone()).unwrap()
    }

    /// Refuses the next status, with these headers.
    pub fn refuse(&self, status: StatusCode, headers: Vec<(&'static str, String)>) {
        *self.github.refusal.lock().unwrap() = Some((status, headers));
    }

    async fn deliver(&self, event: &str, body: Value) {
        let body = body.to_string();
        let mut hooks = self.github.hooks.lock().unwrap().clone();
        hooks.retain(|hook| hook["active"] == true && has_event(hook, &event.into()));
        for hook in hooks {
            let config = &hook["config"];
            assert_eq!(config["content_type"], "json");
            let request = reqwest::Client::new()
                .post(config["url"].as_str().unwrap())
                .header("X-GitHub-Event", event)
                .header("X-GitHub-Delivery", "72d3162e-cc78-11e3-81ab-4c9367dc0958");
            // Without a secret, GitHub does not sign.
            let request = match config["secret"].as_str() {
                Some(secret) => request.header("X-Hub-Signature-256", signature(secret, &body)),
                None => request,
            };
            request.body(body.clone()).send().await.unwrap();
        }
    }

    async fn deliver_pull_request(&self, action: &str, pull_request: &Value) {
        let body = json!({
            "action": action, "number": pull_request["number"], "pull_request": pull_request,
            "repository": repository(), "sender": pull_request["user"],
        });
        self.deliver("pull_request", body).await;
    }

    async fn open(&self, author: &str, branch: &str, repo: Value) -> i64 {
        let opened = {
            let mut all = self.github.pull_requests.lock().unwrap();
            let number = all.len() as i64 + 1;
            all.push(json!({
                "number": number, "title": "Change it", "state": "open", "user": {"login": author},
                "head": {"ref": branch, "sha": format!("{ELSEWHERE}{number:039x}"), "repo": repo},
                "base": {"ref": "main", "sha": commit(1), "repo": {"id": 1}},
            }));
            all.last().unwrap().clone()
        };
        self.deliver_pull_request("opened", &opened).await;
        opened["number"].as_i64().unwrap()
    }
}

fn repository() -> Value {
    json!({"name": "flake", "owner": {"login": "nixsmith"}, "default_branch": "main"})
}

impl TestHost for Server {
    fn host(&self) -> &dyn GitHost {
        &self.host
    }

    async fn webhooks(&self) -> Vec<String> {
        let hooks = self.github.hooks.lock().unwrap();
        hooks.iter().map(ToString::to_string).collect()
    }

    async fn break_webhook(&self, id: &str) {
        let mut hooks = self.github.hooks.lock().unwrap();
        let hook = hooks
            .iter_mut()
            .find(|hook| hook["id"].as_u64() == id.parse().ok());
        let hook = hook.unwrap();
        hook["active"] = false.into();
        hook["events"] = json!(["issues"]);
        hook["config"] =
            json!({"url": "http://wrong", "content_type": "form", "insecure_ssl": "1"});
    }

    async fn push(&self, branch: &str) {
        let (before, after) = {
            let mut commits = self.github.commits.lock().unwrap();
            *commits += 1;
            (commit(*commits - 1), commit(*commits))
        };
        let body = json!({
            "ref": format!("refs/heads/{branch}"), "before": before, "after": after,
            "repository": repository(),
            "head_commit": {"id": after, "message": MESSAGE}, "sender": {"login": "nixsmith"},
        });
        self.deliver("push", body).await;
    }

    async fn open_pull_request(&self) -> i64 {
        self.open("nixsmith", "feature", json!({"id": 1})).await
    }

    async fn open_from_fork(&self) -> i64 {
        self.open("outsider", "from-fork", json!({"id": 2})).await
    }

    async fn close(&self, number: i64) {
        let closed = {
            let mut all = self.github.pull_requests.lock().unwrap();
            let found = all.iter_mut().find(|found| found["number"] == number);
            let found = found.unwrap();
            found["state"] = "closed".into();
            found.clone()
        };
        self.deliver_pull_request("closed", &closed).await;
    }

    async fn statuses(&self, commit: &str) -> Vec<[String; 4]> {
        let all = self.github.statuses.lock().unwrap();
        let mut newest: Vec<Value> = Vec::new();
        for (_, status) in all.iter().filter(|(of, _)| of == commit) {
            newest.retain(|old| old["context"] != status["context"]);
            newest.push(status.clone());
        }
        read_statuses(&newest.into(), "state")
    }
}

const MESSAGE: &str = "Change it\n\nBecause.";
/// How the ids of commits begin that are not on `main`.
const ELSEWHERE: char = 'f';

fn commit(number: u32) -> String {
    format!("{number:040x}")
}

/// These requests need a token that the app signed itself.
async fn require_app(
    State(github): State<Arc<Fake>>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let token = request.headers().get("authorization");
    let token = token.and_then(|token| token.to_str().ok()?.strip_prefix("Bearer "));
    let (content, signature) = token
        .and_then(|token| token.rsplit_once('.'))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap();
    let key = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &github.public_key);
    key.verify(content.as_bytes(), &signature)
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    let claims = content.split_once('.').unwrap().1;
    let claims: Value =
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
    let [start, end] = ["iat", "exp"].map(|claim| claims[claim].as_u64().unwrap());
    if claims["iss"] != "42" || end - start > 600 {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(next.run(request).await)
}

fn signature(secret: &str, body: &str) -> String {
    let signature = sign(&Key::new(HMAC_SHA256, secret.as_bytes()), body.as_bytes());
    let signature = signature.as_ref().iter().map(|byte| format!("{byte:02x}"));
    format!("sha256={}", signature.collect::<String>())
}

fn has_event(hook: &Value, event: &Value) -> bool {
    hook["events"].as_array().unwrap().contains(event)
}

/// The token has to be one that may change webhooks.
fn may_change_hooks(headers: &HeaderMap) -> Result<(), StatusCode> {
    let is_allowed = headers["authorization"] == "Bearer repository_hooks";
    is_allowed.then_some(()).ok_or(StatusCode::FORBIDDEN)
}

/// GitHub does not show secrets.
fn shown(hook: &Value) -> Value {
    let mut hook = hook.clone();
    if let Some(secret) = hook["config"].get_mut("secret") {
        *secret = "********".into();
    }
    hook
}

/// GitHub refuses a second webhook for the same address and event.
fn check_unique(hooks: &[Value], id: u64, wanted: &Value) -> Result<(), StatusCode> {
    let events = wanted["events"].as_array().unwrap();
    let is_taken = hooks.iter().any(|hook| {
        hook["id"] != id
            && hook["config"]["url"] == wanted["config"]["url"]
            && events.iter().any(|event| has_event(hook, event))
    });
    (!is_taken)
        .then_some(())
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)
}

async fn hooks(
    State(github): State<Arc<Fake>>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    may_change_hooks(&headers)?;
    let hooks = github.hooks.lock().unwrap();
    Ok(Json(hooks.iter().map(shown).collect()))
}

async fn create_hook(
    State(github): State<Arc<Fake>>,
    headers: HeaderMap,
    Json(mut hook): Json<Value>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    may_change_hooks(&headers)?;
    let mut hooks = github.hooks.lock().unwrap();
    let id = hooks.last().unwrap()["id"].as_u64().unwrap() + 1;
    check_unique(&hooks, id, &hook)?;
    hook["id"] = id.into();
    hooks.push(hook.clone());
    Ok((StatusCode::CREATED, Json(shown(&hook))))
}

/// The new settings replace all of the old ones, also the secret.
async fn change_hook(
    State(github): State<Arc<Fake>>,
    Path((_, _, id)): Path<(String, String, u64)>,
    headers: HeaderMap,
    Json(wanted): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    may_change_hooks(&headers)?;
    let mut hooks = github.hooks.lock().unwrap();
    check_unique(&hooks, id, &wanted)?;
    let hook = hooks.iter_mut().find(|hook| hook["id"] == id);
    let hook = hook.ok_or(StatusCode::NOT_FOUND)?;
    for part in ["active", "events", "config"] {
        hook[part] = wanted[part].clone();
    }
    Ok(Json(shown(hook)))
}

async fn delete_hook(
    State(github): State<Arc<Fake>>,
    Path((_, _, id)): Path<(String, String, u64)>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    may_change_hooks(&headers)?;
    let mut hooks = github.hooks.lock().unwrap();
    let index = hooks.iter().position(|hook| hook["id"] == id);
    hooks.remove(index.ok_or(StatusCode::NOT_FOUND)?);
    Ok(StatusCode::NO_CONTENT)
}

async fn installation(Path((_, name)): Path<(String, String)>) -> Result<Json<Value>, StatusCode> {
    known(&name).map(|()| Json(json!({"id": 7})))
}

async fn token(
    State(github): State<Arc<Fake>>,
    Json(wanted): Json<Value>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    assert_eq!(wanted["repositories"], json!(["flake"]));
    let permissions = wanted["permissions"].as_object().unwrap();
    let [(permission, access)] = permissions.iter().collect::<Vec<_>>().try_into().unwrap();
    let expected = match permission.as_str() {
        "repository_hooks" | "statuses" => "write",
        _ => "read",
    };
    assert_eq!(access, expected);
    if *github.denied.lock().unwrap() == Some(permission) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let token = json!({"token": permission, "expires_at": "2026-12-27T00:00:00Z"});
    Ok((StatusCode::CREATED, Json(token)))
}

async fn set_status(
    State(github): State<Arc<Fake>>,
    Path((_, _, commit)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(status): Json<Value>,
) -> Response {
    if headers["authorization"] != "Bearer statuses" {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some((code, headers)) = github.refusal.lock().unwrap().take() {
        let mut answer = code.into_response();
        for (name, value) in headers {
            answer.headers_mut().insert(name, value.parse().unwrap());
        }
        return answer;
    }
    let states = ["error", "failure", "pending", "success"];
    assert!(states.contains(&status["state"].as_str().unwrap()));
    let mut statuses = github.statuses.lock().unwrap();
    statuses.push((commit, status.clone()));
    (StatusCode::CREATED, Json(status)).into_response()
}

/// The token has to be one that may read pull requests.
fn may_read_pull_requests(headers: &HeaderMap) -> Result<(), StatusCode> {
    let is_allowed = headers["authorization"] == "Bearer pull_requests";
    is_allowed.then_some(()).ok_or(StatusCode::FORBIDDEN)
}

async fn pull_requests(
    State(github): State<Arc<Fake>>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    may_read_pull_requests(&headers)?;
    let all = github.pull_requests.lock().unwrap();
    let open = all.iter().filter(|found| found["state"] == "open");
    Ok(Json(open.cloned().collect()))
}

async fn pull_request(
    State(github): State<Arc<Fake>>,
    Path((_, _, number)): Path<(String, String, i64)>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    may_read_pull_requests(&headers)?;
    let all = github.pull_requests.lock().unwrap();
    let found = all.iter().find(|found| found["number"] == number);
    found.cloned().map(Json).ok_or(StatusCode::NOT_FOUND)
}

async fn permission(
    Path((_, _, user)): Path<(String, String, String)>,
) -> Result<Json<Value>, StatusCode> {
    let permission = match user.as_str() {
        "nixsmith" => "admin",
        "outsider" => "read",
        _ => return Err(StatusCode::NOT_FOUND),
    };
    Ok(Json(json!({"permission": permission})))
}

async fn compare(Path((_, _, commits)): Path<(String, String, String)>) -> Json<Value> {
    let (_, commit) = commits.split_once("...").unwrap();
    Json(json!({"ahead_by": u32::from(commit.starts_with(ELSEWHERE))}))
}

async fn repo(Path((_, name)): Path<(String, String)>) -> Result<Json<Value>, StatusCode> {
    known(&name).map(|()| Json(json!({"default_branch": "main"})))
}

async fn branches(State(github): State<Arc<Fake>>) -> Json<Value> {
    let commit = commit(*github.commits.lock().unwrap());
    Json(json!([{"name": "main", "commit": {"sha": commit}}]))
}

/// GitHub answers like this if there is no such commit.
async fn one_commit(
    State(github): State<Arc<Fake>>,
    Path((_, _, reference)): Path<(String, String, String)>,
) -> Result<Json<Value>, StatusCode> {
    let newest = commit(*github.commits.lock().unwrap());
    if reference != "main" && reference != newest {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok(Json(json!({"sha": newest, "commit": {"message": MESSAGE}})))
}

fn known(name: &str) -> Result<(), StatusCode> {
    (name == "flake").then_some(()).ok_or(StatusCode::NOT_FOUND)
}
