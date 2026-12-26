mod support;

use std::sync::Arc;

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use nixsmith_forge::{PullRequest, RepoRef, WebhookSecret};
use nixsmith_store::ReadyWebhook;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::{PgPool, query, query_as};
use support::Server;
use support::git_host::{FakeHost, serve_repo, webhook_key};

const ZERO: &str = "0000000000000000000000000000000000000000";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Sender {
    server: Server,
    address: String,
    repo: i64,
    host: Arc<FakeHost>,
}

impl Sender {
    async fn new(pool: PgPool, has_shared_webhook: bool) -> Self {
        let server = Server::start(pool).await;
        let host = FakeHost::new("http://git", has_shared_webhook);
        let repo = serve_repo(&server, "flake", host.clone()).await;
        let base = server.url.trim_end_matches("/cache");
        let address = match has_shared_webhook {
            true => format!("{base}/webhooks/git"),
            false => format!("{base}/webhooks/git/{repo}"),
        };
        Self {
            address,
            repo,
            server,
            host,
        }
    }

    async fn send(
        &self,
        id: &str,
        secret: &WebhookSecret,
        event: &str,
        body: &Value,
    ) -> StatusCode {
        let body = body.to_string();
        let hmac = Key::new(HMAC_SHA256, secret.expose().as_bytes());
        let signature = sign(&hmac, body.as_bytes());
        let signature = signature.as_ref().iter().map(|byte| format!("{byte:02x}"));
        let signature = signature.collect::<String>();
        let request = self.server.http.post(&self.address).body(body);
        let request = request
            .header("X-GitHub-Event", event)
            .header("X-GitHub-Delivery", id)
            .header("X-Hub-Signature-256", format!("sha256={signature}"));
        request.send().await.unwrap().status()
    }

    async fn builds(&self) -> Vec<(String, String)> {
        query_as("SELECT commit_id, state FROM builds ORDER BY id")
            .fetch_all(&self.server.pool)
            .await
            .unwrap()
    }
}

fn secret(repo: Option<i64>, rotation: u32) -> WebhookSecret {
    webhook_key().secret("git", "http://git", repo, rotation)
}

fn push(repo: &str, branch: &str, before: &str, after: &str) -> Value {
    json!({
        "ref": format!("refs/heads/{branch}"), "before": before, "after": after,
        "repository": {"name": repo, "owner": {"login": "Owner"}, "default_branch": "main"},
    })
}

#[sqlx::test(migrations = false)]
async fn a_signed_push_starts_exactly_one_build(pool: PgPool) {
    let sender = Sender::new(pool, false).await;
    let secret = secret(Some(sender.repo), 0);
    let first = push("flake", "main", ZERO, A);
    let send = async |id: &str, body: &Value| sender.send(id, &secret, "push", body).await;
    assert_eq!(send("1", &first).await, StatusCode::ACCEPTED);
    assert_eq!(send("1", &first).await, StatusCode::NO_CONTENT);
    let other = push("flake", "other", ZERO, B);
    assert_eq!(send("2", &other).await, StatusCode::NO_CONTENT);
    let ping = sender.send("3", &secret, "ping", &json!({})).await;
    assert_eq!(ping, StatusCode::NO_CONTENT);
    assert_eq!(sender.builds().await, [(A.into(), "queued".into())]);
    let another = push("another", "main", ZERO, B);
    assert_eq!(send("4", &another).await, StatusCode::BAD_REQUEST);
    let unreadable = json!({"ref": 1});
    assert_eq!(send("5", &unreadable).await, StatusCode::BAD_REQUEST);
    assert_eq!(sender.builds().await.len(), 1);
}

#[sqlx::test(migrations = false)]
async fn an_event_about_a_pull_request_only_says_what_to_look_at(pool: PgPool) {
    let sender = Sender::new(pool, false).await;
    let secret = secret(Some(sender.repo), 0);
    let event = |state: &str, commit: &str| {
        json!({
            "action": "synchronize", "number": 7,
            "pull_request": {"state": state, "head": {"sha": commit}},
            "repository": {"name": "flake", "owner": {"login": "owner"}, "default_branch": "main"},
        })
    };
    let send = async |body: &Value| sender.send("1", &secret, "pull_request", body).await;
    let is_due_soon = async || {
        let soon = "SELECT check_at > now() AND check_at < now() + interval '2 minutes' FROM repos";
        let row: (bool,) = query_as(soon).fetch_one(&sender.server.pool).await.unwrap();
        row.0
    };
    let later = "UPDATE repos SET check_at = now() + interval '10 minutes'";
    query(later).execute(&sender.server.pool).await.unwrap();

    // The host does not know this commit yet, or no longer.
    let open = |commit: &str| PullRequest {
        number: 7,
        title: "Change it".into(),
        author: Some("alex".into()),
        commit: commit.into(),
        target_branch: "main".into(),
        is_from_fork: false,
    };
    sender.host.pull_requests.lock().unwrap().push(open(B));
    assert_eq!(send(&event("open", A)).await, StatusCode::ACCEPTED);
    assert!(sender.builds().await.is_empty());
    assert!(is_due_soon().await);

    query(later).execute(&sender.server.pool).await.unwrap();
    assert_eq!(send(&event("open", B)).await, StatusCode::ACCEPTED);
    assert_eq!(sender.builds().await, [(B.into(), "queued".into())]);
    assert!(!is_due_soon().await);
    sender.host.pull_requests.lock().unwrap().clear();
    assert_eq!(send(&event("closed", B)).await, StatusCode::ACCEPTED);
    let database = &sender.server.database;
    assert_eq!(database.superseded_builds().await.unwrap().len(), 1);
    assert!(!is_due_soon().await);
}

/// Recorded by GitHub, from github.com/octokit/webhooks.
#[sqlx::test(migrations = false)]
async fn a_recorded_push_of_github_starts_a_build(pool: PgPool) {
    let sender = Sender::new(pool, true).await;
    sender.server.repos.send_modify(|repos| {
        repos.get_mut("flake").unwrap().repo = RepoRef {
            owner: "Codertocat".into(),
            name: "Hello-World".into(),
        };
    });
    let body = serde_json::from_str(include_str!("data/github-push.json")).unwrap();
    let secret = secret(None, 0);
    let status = sender.send("1", &secret, "push", &body).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let commit = "6113728f27ae82c7b1a177c8d03f9e96e0adf246";
    assert_eq!(sender.builds().await, [(commit.into(), "queued".into())]);
}

#[sqlx::test(migrations = false)]
async fn a_bad_signature_is_refused(pool: PgPool) {
    let sender = Sender::new(pool, false).await;
    let body = push("flake", "main", ZERO, A);
    for secret in [
        secret(Some(sender.repo), 1),
        secret(Some(sender.repo + 1), 0),
        secret(None, 0),
        // The server that the git host had before.
        webhook_key().secret("git", "http://old", Some(sender.repo), 0),
    ] {
        let status = sender.send("1", &secret, "push", &body).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let unsigned = sender.server.http.post(&sender.address);
    let unsigned = unsigned
        .header("X-GitHub-Event", "push")
        .body(body.to_string());
    let status = unsigned.send().await.unwrap().status();
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(sender.builds().await.is_empty());
}

#[sqlx::test(migrations = false)]
async fn both_secrets_work_while_one_replaces_the_other(pool: PgPool) {
    let sender = Sender::new(pool, false).await;
    let [old, new] = [0, 1].map(|rotation| secret(Some(sender.repo), rotation));
    for rotation in [0, 1] {
        let ready = ReadyWebhook {
            host_id: "7",
            host_url: "http://git",
            rotation,
            secret_fingerprint: "print",
        };
        let database = &sender.server.database;
        let saved = database.webhook_ready("git", Some(sender.repo), &ready);
        saved.await.unwrap();
    }
    sender.server.repos.send_modify(|repos| {
        repos.get_mut("flake").unwrap().webhook_rotation = 1;
    });
    let first = push("flake", "main", ZERO, A);
    let second = push("flake", "main", A, B);
    assert_eq!(
        sender.send("1", &old, "push", &first).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        sender.send("2", &new, "push", &second).await,
        StatusCode::ACCEPTED
    );
}

#[sqlx::test(migrations = false)]
async fn one_address_serves_all_repos_of_an_app(pool: PgPool) {
    let mut sender = Sender::new(pool, true).await;
    let secret = secret(None, 0);
    let unknown = push("unknown", "main", ZERO, B);
    let status = sender.send("1", &secret, "push", &unknown).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let known = push("flake", "main", ZERO, A);
    let status = sender.send("2", &secret, "push", &known).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(sender.builds().await.len(), 1);
    // The address with a repo is only for hosts with one webhook per repo.
    sender.address = format!("{}/{}", sender.address, sender.repo);
    let status = sender.send("3", &secret, "push", &known).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
