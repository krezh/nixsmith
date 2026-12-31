use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures::FutureExt;
use futures::future::BoxFuture;
use nixsmith_core::CommitStatus;
use reqwest::{Client, Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;

use super::app::App;
use super::webhook::{Hook, body};
use crate::client::{client, or_nothing, read, send, status_body};
use crate::commit::{SingleCommit, encode_reference, or_not_found};
use crate::pull_request::{Access, HostPullRequest};
use crate::{
    Branch, Commit, GitAccess, GitHost, Heads, HostError, PullRequest, RepoRef, WantedWebhook,
};

const API_VERSION: &str = "2026-03-10";
const PAGE: usize = 100;
/// Tokens for a repo are valid for an hour.
const TOKEN_AGE: Duration = Duration::from_secs(50 * 60);

/// GitHub, or a GitHub Enterprise Server, through a GitHub App.
///
/// The app needs read access to `contents` and write access to `statuses` and `repository_hooks`.
/// If pull requests are built, it also needs read access to `pull_requests`. Its own webhook is
/// not used.
pub struct GitHub {
    http: Client,
    url: String,
    api: String,
    app: Option<App>,
    tokens: Mutex<HashMap<(RepoRef, Permission), (String, Instant)>>,
}

/// What a token is for. Each has only one, since the one for contents goes into requests of pods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
enum Permission {
    Contents,
    PullRequests,
    RepositoryHooks,
    Statuses,
}

impl Permission {
    fn access(self) -> &'static str {
        match self {
            Self::Contents | Self::PullRequests => "read",
            Self::RepositoryHooks | Self::Statuses => "write",
        }
    }

    /// How GitHub names it in the settings of an app.
    fn label(self) -> &'static str {
        match self {
            Self::Contents => "Contents",
            Self::PullRequests => "Pull requests",
            Self::RepositoryHooks => "Webhooks",
            Self::Statuses => "Commit statuses",
        }
    }
}

impl GitHub {
    /// Without an app, only public repos can be read.
    pub fn new(url: &str, app: Option<App>) -> Result<Self, reqwest::Error> {
        let url = url.trim_end_matches('/');
        let api = match url {
            "https://github.com" => "https://api.github.com".into(),
            _ => format!("{url}/api/v3"),
        };
        Ok(Self {
            http: client()?,
            url: url.into(),
            api,
            app,
            tokens: Mutex::default(),
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.api));
        request
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
    }

    fn as_app(&self, method: Method, path: &str) -> Result<RequestBuilder, HostError> {
        let app = self.app.as_ref().ok_or(HostError::BadCredentials)?;
        let token = app.token().map_err(|_| HostError::BadCredentials)?;
        Ok(self.request(method, path).bearer_auth(token))
    }

    /// A token for this one repo. Nothing without an app.
    async fn token(
        &self,
        repo: &RepoRef,
        permission: Permission,
    ) -> Result<Option<String>, HostError> {
        if self.app.is_none() {
            return Ok(None);
        }
        // Also makes others wait that need the same token.
        let mut tokens = self.tokens.lock().await;
        let key = (repo.clone(), permission);
        if let Some((token, created)) = tokens.get(&key)
            && created.elapsed() < TOKEN_AGE
        {
            return Ok(Some(token.clone()));
        }
        let created = Instant::now();
        let request = self.as_app(Method::GET, &format!("/repos/{repo}/installation"))?;
        let what = format!("an installation of the GitHub App on {repo}");
        let installation: Installation = read(request, what).await?;
        let path = format!("/app/installations/{}/access_tokens", installation.id);
        let permissions = HashMap::from([(permission, permission.access())]);
        let body = json!({"repositories": [repo.name], "permissions": permissions});
        let request = self.as_app(Method::POST, &path)?.json(&body);
        let token: Result<Token, _> = read(request, "the installation").await;
        let token = token.map_err(|error| match error {
            HostError::Refused { status, .. } if status == StatusCode::UNPROCESSABLE_ENTITY => {
                HostError::NotAllowed(format!(
                    "the GitHub App has no {} access to \"{}\". Allow it under \"Permissions & \
                     events\" in its settings, and accept that for the installation",
                    permission.access(),
                    permission.label()
                ))
            }
            error => error,
        })?;
        tokens.insert(key, (token.token.clone(), created));
        Ok(Some(token.token))
    }

    async fn get<T: DeserializeOwned>(&self, repo: &RepoRef, path: &str) -> Result<T, HostError> {
        self.get_with(repo, Permission::Contents, path).await
    }

    async fn get_with<T: DeserializeOwned>(
        &self,
        repo: &RepoRef,
        permission: Permission,
        path: &str,
    ) -> Result<T, HostError> {
        let mut request = self.request(Method::GET, &format!("/repos/{repo}{path}"));
        if let Some(token) = self.token(repo, permission).await? {
            request = request.bearer_auth(token);
        }
        read(request, repo.to_string()).await
    }

    /// Reads every page of a list. The path already has a query.
    async fn list<T: DeserializeOwned>(
        &self,
        repo: &RepoRef,
        permission: Permission,
        path: &str,
    ) -> Result<Vec<T>, HostError> {
        let mut all = Vec::new();
        for page in 1.. {
            let path = format!("{path}&per_page={PAGE}&page={page}");
            let more: Vec<T> = self.get_with(repo, permission, &path).await?;
            let is_last = more.len() < PAGE;
            all.extend(more);
            if is_last {
                break;
            }
        }
        Ok(all)
    }

    /// A request about the repo's webhooks.
    async fn webhooks(
        &self,
        method: Method,
        repo: &RepoRef,
        path: &str,
    ) -> Result<RequestBuilder, HostError> {
        let token = self.token(repo, Permission::RepositoryHooks).await?;
        let token = token.ok_or(HostError::BadCredentials)?;
        let request = self.request(method, &format!("/repos/{repo}/hooks{path}"));
        Ok(request.bearer_auth(token))
    }

    async fn delete_webhook(&self, repo: &RepoRef, id: &str) -> Result<(), HostError> {
        let path = format!("/{}", encode_reference(id)?);
        let request = self.webhooks(Method::DELETE, repo, &path).await?;
        match send(request, "the webhook").await {
            Ok(_) | Err(HostError::NotFound(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl GitHost for GitHub {
    fn url(&self) -> &str {
        &self.url
    }

    fn ensure_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        wanted: &'a WantedWebhook,
    ) -> BoxFuture<'a, Result<String, HostError>> {
        async move {
            let create = self.webhooks(Method::POST, repo, "").await?;
            let hooks: Vec<Hook> = self
                .list(repo, Permission::RepositoryHooks, "/hooks?")
                .await?;
            let known = hooks.iter().find(|hook| hook.is_known(wanted));
            let kept = known.or_else(|| hooks.iter().find(|hook| hook.has_address(wanted)));
            let Some(kept) = kept else {
                let hook: Hook = read(create.json(&body(wanted)), repo.to_string()).await?;
                return Ok(hook.id.to_string());
            };
            // Before the change, since GitHub refuses two with the same address.
            for hook in &hooks {
                if hook.id != kept.id && hook.has_address(wanted) {
                    self.delete_webhook(repo, &hook.id.to_string()).await?;
                }
            }
            let is_ready = wanted.has_secret && kept.is_known(wanted) && kept.is_as(wanted);
            if !is_ready {
                let path = format!("/{}", kept.id);
                let request = self.webhooks(Method::PATCH, repo, &path).await?;
                send(request.json(&body(wanted)), "the webhook").await?;
            }
            Ok(kept.id.to_string())
        }
        .boxed()
    }

    fn remove_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        id: &'a str,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        self.delete_webhook(repo, id).boxed()
    }

    fn heads<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<Heads, HostError>> {
        async move {
            let details: Repository = self.get(repo, "").await?;
            let branches: Vec<HostBranch> =
                self.list(repo, Permission::Contents, "/branches?").await?;
            let branches = branches.into_iter().map(|branch| Branch {
                name: branch.name,
                commit: branch.commit.sha,
            });
            Ok(Heads {
                default_branch: details.default_branch,
                branches: branches.collect(),
            })
        }
        .boxed()
    }

    fn pull_requests<'a>(
        &'a self,
        repo: &'a RepoRef,
    ) -> BoxFuture<'a, Result<Vec<PullRequest>, HostError>> {
        async move {
            // Oldest first, so that none moves to another page when a new one is opened.
            let path = "/pulls?state=open&sort=created&direction=asc";
            let found: Vec<HostPullRequest> =
                self.list(repo, Permission::PullRequests, path).await?;
            let found = found.into_iter();
            Ok(found.filter_map(HostPullRequest::open).collect())
        }
        .boxed()
    }

    fn pull_request<'a>(
        &'a self,
        repo: &'a RepoRef,
        number: i64,
    ) -> BoxFuture<'a, Result<Option<PullRequest>, HostError>> {
        async move {
            let path = format!("/pulls/{number}");
            let found = self.get_with(repo, Permission::PullRequests, &path).await;
            let found: Option<HostPullRequest> = or_nothing(found)?;
            Ok(found.and_then(HostPullRequest::open))
        }
        .boxed()
    }

    fn can_write<'a>(
        &'a self,
        repo: &'a RepoRef,
        user: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        async move {
            let path = format!("/collaborators/{}/permission", encode_reference(user)?);
            let found = self.get_with(repo, Permission::PullRequests, &path).await;
            let found: Option<Access> = or_nothing(found)?;
            Ok(found.is_some_and(|access| access.can_write()))
        }
        .boxed()
    }

    fn is_on_branch<'a>(
        &'a self,
        repo: &'a RepoRef,
        branch: &'a str,
        commit: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        async move {
            let [branch, commit] = [encode_reference(branch)?, encode_reference(commit)?];
            let path = format!("/compare/{branch}...{commit}?per_page=1");
            let found: Option<Comparison> = or_nothing(self.get(repo, &path).await)?;
            Ok(found.is_some_and(|found| found.ahead_by == 0))
        }
        .boxed()
    }

    fn product(&self) -> &'static str {
        "GitHub"
    }

    fn resolve<'a>(
        &'a self,
        repo: &'a RepoRef,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Commit, HostError>> {
        async move {
            let path = format!("/commits/{}", encode_reference(reference)?);
            let found: Result<SingleCommit, _> = self.get(repo, &path).await;
            found
                .map(Into::into)
                .map_err(|error| or_not_found(error, reference))
        }
        .boxed()
    }

    fn git_access<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<GitAccess, HostError>> {
        async move {
            let token = self.token(repo, Permission::Contents).await?;
            Ok(GitAccess {
                url: format!("{}/{repo}.git", self.url),
                credentials: token.map(|token| ("x-access-token".into(), token)),
            })
        }
        .boxed()
    }

    fn set_status<'a>(
        &'a self,
        repo: &'a RepoRef,
        commit: &'a str,
        status: &'a CommitStatus,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        async move {
            let token = self.token(repo, Permission::Statuses).await?;
            let token = token.ok_or(HostError::BadCredentials)?;
            let path = format!("/repos/{repo}/statuses/{}", encode_reference(commit)?);
            let request = self.request(Method::POST, &path).bearer_auth(token);
            let sent = send(request.json(&status_body(status)), "the commit").await;
            sent.map(drop)
        }
        .boxed()
    }
}

/// What a commit has that a branch does not.
#[derive(Deserialize)]
struct Comparison {
    ahead_by: u64,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

#[derive(Deserialize)]
struct Repository {
    default_branch: String,
}

#[derive(Deserialize)]
struct HostBranch {
    name: String,
    commit: HostCommit,
}

#[derive(Deserialize)]
struct HostCommit {
    sha: String,
}
