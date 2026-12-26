use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use nixsmith_forge::{Forgejo, GitHost};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::time::sleep;

use super::{TestHost, read_statuses};

/// A Forgejo or Gitea of its own, with a webhook that is not Nixsmith's.
pub struct Server {
    program: &'static str,
    folder: PathBuf,
    url: String,
    token: String,
    outsider: String,
    http: Client,
    host: Option<Forgejo>,
    _server: Child,
}

impl Server {
    /// Each test needs a name of its own.
    pub async fn start(program: &'static str, test: &str) -> Self {
        let port = free_port();
        let folder = format!("nixsmith-{program}-{test}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.display();
        // Neither sends webhooks to private addresses otherwise.
        let allow = match program {
            "gitea" => "ALLOWED_HOST_LIST = loopback",
            _ => "[webhook]\nALLOWED_HOST_LIST = loopback",
        };
        let settings = format!(
            "RUN_MODE = prod
WORK_PATH = {path}
[server]
HTTP_ADDR = 127.0.0.1
HTTP_PORT = {port}
ROOT_URL = http://127.0.0.1:{port}/
DISABLE_SSH = true
OFFLINE_MODE = true
[database]
DB_TYPE = sqlite3
PATH = {path}/data.db
[security]
INSTALL_LOCK = true
{allow}
[log]
LEVEL = Error
"
        );
        std::fs::write(folder.join("app.ini"), settings).unwrap();
        run(program, &folder, &["migrate"]).await;
        let token = create_user(program, &folder, "nixsmith", &["--admin"]).await;
        let outsider = create_user(program, &folder, "outsider", &[]).await;
        let server = command(program, &folder, &["web"]).spawn().unwrap();
        let mut server = Self {
            program,
            url: format!("http://127.0.0.1:{port}"),
            token,
            outsider,
            http: Client::new(),
            host: None,
            folder,
            _server: server,
        };
        server.host = Some(Forgejo::new(&server.url, Some(server.token.clone())).unwrap());
        server.prepare().await;
        server
    }

    async fn prepare(&self) {
        let mut tries = 0;
        while self.request(Method::GET, "version").send().await.is_err() {
            tries += 1;
            assert!(tries < 200, "{} did not start", self.program);
            sleep(Duration::from_millis(100)).await;
        }
        let repo = json!({"name": "flake", "default_branch": "main"});
        self.send(Method::POST, "user/repos", &repo).await;
        repair_hooks(&self.folder);
        self.push("main").await;
        let config = json!({"url": "http://someone.else/hook", "content_type": "json"});
        let hook = json!({"type": "gitea", "config": config, "events": ["push"], "active": false});
        self.send(Method::POST, "repos/nixsmith/flake/hooks", &hook)
            .await;
    }

    /// What the webhook with this address reports.
    pub async fn webhook_events(&self, address: &str) -> Value {
        let request = self.request(Method::GET, "repos/nixsmith/flake/hooks");
        let hooks: Value = request.send().await.unwrap().json().await.unwrap();
        let mut hooks = hooks.as_array().unwrap().iter();
        let hook = hooks.find(|hook| hook["config"]["url"] == address);
        hook.unwrap()["events"].clone()
    }

    /// Opens a pull request as `outsider` without a fork, by pushing right into the repo.
    pub async fn push_for_review(&self) {
        let clone = self.folder.join("clone");
        let clone = clone.to_str().unwrap();
        let server = self.url.strip_prefix("http://").unwrap();
        let address = format!("http://outsider:only-for-tests@{server}/nixsmith/flake.git");
        git(&["clone", "--quiet", &address, clone]).await;
        let commit = ["commit", "--quiet", "--allow-empty", "-m", "For review"];
        git(&[&["-C", clone][..], &commit].concat()).await;
        let push = [
            "push",
            "--quiet",
            "origin",
            "HEAD:refs/for/main",
            "-o",
            "topic=review",
        ];
        git(&[&["-C", clone][..], &push].concat()).await;
    }

    /// Adds a commit to a new branch of a repo.
    async fn add_branch(&self, token: &str, repo: &str, branch: &str) {
        let body = json!({
            "content": "eA==", "message": "change", "branch": "main", "new_branch": branch,
        });
        let path = format!("repos/{repo}/contents/{branch}");
        self.send_as(token, Method::POST, &path, &body).await;
    }

    async fn open(&self, token: &str, head: &str) -> i64 {
        let body = json!({"title": "Change it", "head": head, "base": "main"});
        let path = "repos/nixsmith/flake/pulls";
        let opened = self.send_as(token, Method::POST, path, &body).await;
        opened["number"].as_i64().unwrap()
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.request_as(&self.token, method, path)
    }

    fn request_as(&self, token: &str, method: Method, path: &str) -> RequestBuilder {
        let request = self
            .http
            .request(method, format!("{}/api/v1/{path}", self.url));
        request.header("authorization", format!("token {token}"))
    }

    async fn send(&self, method: Method, path: &str, body: &Value) -> Value {
        self.send_as(&self.token, method, path, body).await
    }

    async fn send_as(&self, token: &str, method: Method, path: &str, body: &Value) -> Value {
        let request = self.request_as(token, method, path).json(body);
        let answer = request.send().await.unwrap();
        let (status, text) = (answer.status(), answer.text().await.unwrap());
        assert!(
            status.is_success(),
            "{} {path}: {status} {text}",
            self.program
        );
        serde_json::from_str(&text).unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl TestHost for Server {
    fn host(&self) -> &dyn GitHost {
        self.host.as_ref().unwrap()
    }

    async fn webhooks(&self) -> Vec<String> {
        let request = self.request(Method::GET, "repos/nixsmith/flake/hooks");
        let hooks: Value = request.send().await.unwrap().json().await.unwrap();
        let hooks = hooks.as_array().unwrap().iter();
        hooks
            .map(|hook| hook["config"]["url"].as_str().unwrap().into())
            .collect()
    }

    async fn break_webhook(&self, id: &str) {
        let body = json!({
            "active": false, "events": ["issues"], "branch_filter": "other",
            "config": {"url": "http://wrong.address/", "content_type": "form"},
        });
        let path = format!("repos/nixsmith/flake/hooks/{id}");
        self.send(Method::PATCH, &path, &body).await;
    }

    async fn push(&self, branch: &str) {
        let name = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let body = json!({"content": "eA==", "message": "change", "branch": branch});
        let path = format!("repos/nixsmith/flake/contents/{name}");
        self.send(Method::POST, &path, &body).await;
    }

    async fn open_pull_request(&self) -> i64 {
        self.add_branch(&self.token, "nixsmith/flake", "feature")
            .await;
        self.open(&self.token, "feature").await
    }

    async fn open_from_fork(&self) -> i64 {
        let forks = "repos/nixsmith/flake/forks";
        self.send_as(&self.outsider, Method::POST, forks, &json!({}))
            .await;
        repair_hooks(&self.folder);
        self.add_branch(&self.outsider, "outsider/flake", "from-fork")
            .await;
        self.open(&self.outsider, "outsider:from-fork").await
    }

    async fn close(&self, pull_request: i64) {
        let path = format!("repos/nixsmith/flake/pulls/{pull_request}");
        self.send(Method::PATCH, &path, &json!({"state": "closed"}))
            .await;
    }

    async fn statuses(&self, commit: &str) -> Vec<[String; 4]> {
        let path = format!("repos/nixsmith/flake/commits/{commit}/status");
        let answer = self.request(Method::GET, &path).send().await.unwrap();
        let combined: Value = answer.json().await.unwrap();
        read_statuses(&combined["statuses"], "status")
    }
}

/// Returns a token of the new user.
async fn create_user(program: &str, folder: &Path, name: &str, options: &[&str]) -> String {
    let email = format!("{name}@localhost");
    let user = [
        "admin",
        "user",
        "create",
        "--username",
        name,
        "--password",
        "only-for-tests",
        "--email",
        &email,
        "--must-change-password=false",
    ];
    run(program, folder, &[&user, options].concat()).await;
    let token = [
        "admin",
        "user",
        "generate-access-token",
        "--username",
        name,
        "--token-name",
        "test",
        "--raw",
        "--scopes",
        "write:repository,write:user",
    ];
    run(program, folder, &token).await.trim().into()
}

async fn git(arguments: &[&str]) {
    let mut command = Command::new("git");
    let command = command.args(arguments).env("GIT_TERMINAL_PROMPT", "0");
    let identity = [
        ("GIT_AUTHOR_NAME", "outsider"),
        ("GIT_AUTHOR_EMAIL", "outsider@localhost"),
        ("GIT_COMMITTER_NAME", "outsider"),
        ("GIT_COMMITTER_EMAIL", "outsider@localhost"),
        // Not the settings of whoever runs the tests.
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ];
    let output = command.envs(identity).output().await.unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {arguments:?}: {errors}");
}

/// The git hooks start with `/usr/bin/env bash`, which does not exist in the sandbox of Nix.
fn repair_hooks(folder: &Path) {
    let programs = std::env::var_os("PATH").unwrap();
    let bash = std::env::split_paths(&programs).map(|folder| folder.join("bash"));
    let bash = bash.into_iter().find(|bash| bash.exists()).unwrap();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            repair_hooks(&path);
        } else if let Ok(text) = std::fs::read_to_string(&path)
            && let Some(rest) = text.strip_prefix("#!/usr/bin/env bash")
        {
            std::fs::write(&path, format!("#!{}{rest}", bash.display())).unwrap();
        }
    }
}

/// Free again once this returns, for the server to take.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn command(program: &str, folder: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .arg("--config")
        .arg(folder.join("app.ini"))
        .env("HOME", folder)
        .env("USER", "nixsmith")
        .stdout(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn run(program: &str, folder: &Path, arguments: &[&str]) -> String {
    let mut command = command(program, folder, arguments);
    let output = command.stdout(Stdio::piped()).output().await;
    let output = output.unwrap_or_else(|error| panic!("could not start {program}: {error}"));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{program} {arguments:?}: {text}");
    text
}
