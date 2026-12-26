use std::sync::{Arc, Mutex};

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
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
    config: Mutex<Value>,
    secret: Mutex<String>,
    events: Mutex<Vec<&'static str>>,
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
            config: Mutex::new(json!({"url": "http://old", "content_type": "form"})),
            secret: Mutex::default(),
            events: Mutex::new(vec!["push", "pull_request"]),
            commits: Mutex::new(1),
            pull_requests: Mutex::default(),
            statuses: Mutex::default(),
            refusal: Mutex::default(),
        });
        let as_app = Router::new()
            .route("/app", get(app))
            .route("/app/hook/config", get(config).patch(set_config))
            .route("/repos/{owner}/{repo}/installation", get(installation))
            .route("/app/installations/7/access_tokens", post(token))
            .route_layer(from_fn_with_state(github.clone(), require_app));
        let as_installation = Router::new()
            .route("/repos/{owner}/{repo}", get(repo))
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

    pub fn send_only(&self, events: &[&'static str]) {
        *self.github.events.lock().unwrap() = events.into();
    }

    /// Refuses the next status, with these headers.
    pub fn refuse(&self, status: StatusCode, headers: Vec<(&'static str, String)>) {
        *self.github.refusal.lock().unwrap() = Some((status, headers));
    }

    async fn deliver(&self, event: &str, body: Value) {
        let body = body.to_string();
        let secret = self.github.secret.lock().unwrap().clone();
        let signature = sign(&Key::new(HMAC_SHA256, secret.as_bytes()), body.as_bytes());
        let signature = signature.as_ref().iter().map(|byte| format!("{byte:02x}"));
        let signature: String = signature.collect();
        let url = self.webhooks().await.remove(0);
        let request = reqwest::Client::new().post(url).body(body);
        let request = request
            .header("X-GitHub-Event", event)
            .header("X-GitHub-Delivery", "72d3162e-cc78-11e3-81ab-4c9367dc0958")
            .header("X-Hub-Signature-256", format!("sha256={signature}"));
        request.send().await.unwrap();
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
        // There is always exactly one, so it is only counted once it is Nixsmith's.
        let url = self.github.config.lock().unwrap()["url"].clone();
        let url = url.as_str().unwrap().to_owned();
        (url != "http://old").then_some(url).into_iter().collect()
    }

    async fn break_webhook(&self, _id: &str) {
        let broken = json!({"url": "http://wrong", "content_type": "form", "insecure_ssl": "1"});
        *self.github.config.lock().unwrap() = broken;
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

async fn app(State(github): State<Arc<Fake>>) -> Json<Value> {
    Json(json!({"id": 42, "events": *github.events.lock().unwrap()}))
}

async fn config(State(github): State<Arc<Fake>>) -> Json<Value> {
    Json(github.config.lock().unwrap().clone())
}

async fn set_config(State(github): State<Arc<Fake>>, Json(new): Json<Value>) -> Json<Value> {
    let mut config = new;
    let secret = config.as_object_mut().unwrap().remove("secret");
    if let Some(secret) = secret {
        *github.secret.lock().unwrap() = secret.as_str().unwrap().into();
    }
    *github.config.lock().unwrap() = config.clone();
    Json(config)
}

async fn installation(Path((_, name)): Path<(String, String)>) -> Result<Json<Value>, StatusCode> {
    known(&name).map(|()| Json(json!({"id": 7})))
}

async fn token(Json(wanted): Json<Value>) -> (StatusCode, Json<Value>) {
    assert_eq!(wanted["repositories"], json!(["flake"]));
    let permissions = wanted["permissions"].as_object().unwrap();
    let [(permission, access)] = permissions.iter().collect::<Vec<_>>().try_into().unwrap();
    let expected = match permission.as_str() {
        "statuses" => "write",
        _ => "read",
    };
    assert_eq!(access, expected);
    let token = json!({"token": permission, "expires_at": "2026-12-27T00:00:00Z"});
    (StatusCode::CREATED, Json(token))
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
