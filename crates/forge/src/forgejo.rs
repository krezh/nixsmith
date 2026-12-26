use futures::FutureExt;
use futures::future::BoxFuture;
use nixsmith_core::CommitStatus;
use reqwest::{Client, Method, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::client::{client, or_nothing, read, send, status_body};
use crate::commit::{SingleCommit, encode_reference, or_not_found};
use crate::pull_request::{Access, HostPullRequest};
use crate::{
    Branch, Commit, GitAccess, GitHost, Heads, HostError, PullRequest, RepoRef, WantedWebhook,
};

/// Forgejo, and Gitea, whose API is the same for everything used here.
///
/// The token needs the scope `write:repository`, and its user admin rights on each repo.
pub struct Forgejo {
    http: Client,
    url: String,
    token: Option<String>,
}

/// The admin may have set a smaller page than this, so only an empty page is the last.
const PAGE: u32 = 50;

/// Each event as it is asked for, and as the host names it afterwards. `pull_request` alone would
/// also mean labels, reviews and comments.
const PUSH: (&str, &str) = ("push", "push");
const PULL_REQUESTS: [(&str, &str); 2] = [
    ("pull_request_only", "pull_request"),
    ("pull_request_sync", "pull_request_sync"),
];

fn events(wanted: &WantedWebhook) -> impl Iterator<Item = (&'static str, &'static str)> {
    let pull_requests = PULL_REQUESTS.into_iter().filter(|_| wanted.pull_requests);
    [PUSH].into_iter().chain(pull_requests)
}

fn events_to_ask_for(wanted: &WantedWebhook) -> Vec<&'static str> {
    events(wanted).map(|(asked, _)| asked).collect()
}

impl Forgejo {
    /// Without a token, only public repos can be read.
    pub fn new(url: &str, token: Option<String>) -> Result<Self, reqwest::Error> {
        Ok(Self {
            http: client()?,
            url: url.trim_end_matches('/').into(),
            token,
        })
    }

    fn request(&self, method: Method, repo: &RepoRef, path: &str) -> RequestBuilder {
        let url = format!("{}/api/v1/repos/{repo}{path}", self.url);
        let request = self.http.request(method, url);
        match &self.token {
            Some(token) => request.header("authorization", format!("token {token}")),
            None => request,
        }
    }

    /// Reads every page of a list. The path already has a query.
    async fn list<T: DeserializeOwned>(
        &self,
        repo: &RepoRef,
        path: &str,
    ) -> Result<Vec<T>, HostError> {
        let mut all = Vec::new();
        for page in 1.. {
            let path = format!("{path}&limit={PAGE}&page={page}");
            let request = self.request(Method::GET, repo, &path);
            let more: Vec<T> = read(request, repo.to_string()).await?;
            if more.is_empty() {
                break;
            }
            all.extend(more);
        }
        Ok(all)
    }

    async fn hooks(&self, repo: &RepoRef) -> Result<Vec<Hook>, HostError> {
        self.list(repo, "/hooks?").await.map_err(needs_admin)
    }

    async fn create(&self, repo: &RepoRef, wanted: &WantedWebhook) -> Result<Hook, HostError> {
        let body = json!({
            "type": "gitea",
            "active": true,
            "events": events_to_ask_for(wanted),
            "config": {
                "url": wanted.address,
                "content_type": "json",
                "secret": wanted.secret.expose(),
            },
        });
        let request = self.request(Method::POST, repo, "/hooks").json(&body);
        read(request, repo.to_string()).await.map_err(needs_admin)
    }

    async fn repair(
        &self,
        repo: &RepoRef,
        id: i64,
        wanted: &WantedWebhook,
    ) -> Result<(), HostError> {
        let body = json!({
            "active": true,
            "events": events_to_ask_for(wanted),
            "branch_filter": "",
            "authorization_header": "",
            "config": {"url": wanted.address, "content_type": "json"},
        });
        let request = self.request(Method::PATCH, repo, &format!("/hooks/{id}"));
        let answer = send(request.json(&body), "the webhook").await;
        answer.map(drop).map_err(needs_admin)
    }

    async fn delete(&self, repo: &RepoRef, id: i64) -> Result<(), HostError> {
        let request = self.request(Method::DELETE, repo, &format!("/hooks/{id}"));
        match send(request, "the webhook").await {
            Ok(_) | Err(HostError::NotFound(_)) => Ok(()),
            Err(error) => Err(needs_admin(error)),
        }
    }
}

impl GitHost for Forgejo {
    fn url(&self) -> &str {
        &self.url
    }

    fn ensure_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        wanted: &'a WantedWebhook,
    ) -> BoxFuture<'a, Result<String, HostError>> {
        async move {
            let hooks = self.hooks(repo).await?;
            let is_known = |hook: &Hook| Some(hook.id.to_string()) == wanted.known_id;
            let known = hooks
                .iter()
                .find(|hook| wanted.has_secret && is_known(hook));
            let kept = match known {
                Some(hook) if hook.is_as(wanted) => hook.id,
                Some(hook) => {
                    self.repair(repo, hook.id, wanted).await?;
                    hook.id
                }
                // Both hosts ignore a new secret for an existing webhook without a word. The old
                // one goes last, so no event is lost.
                None => self.create(repo, wanted).await?.id,
            };
            for hook in &hooks {
                if hook.id != kept && (is_known(hook) || hook.config.url == wanted.address) {
                    self.delete(repo, hook.id).await?;
                }
            }
            Ok(kept.to_string())
        }
        .boxed()
    }

    fn remove_webhook<'a>(
        &'a self,
        repo: &'a RepoRef,
        id: &'a str,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        async move {
            match id.parse() {
                Ok(id) => self.delete(repo, id).await,
                Err(_) => Ok(()),
            }
        }
        .boxed()
    }

    fn heads<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<Heads, HostError>> {
        async move {
            let request = self.request(Method::GET, repo, "");
            let details: Repository = read(request, repo.to_string()).await?;
            // An empty repo has none, and some versions call that an error.
            let branches: Vec<HostBranch> = match details.empty {
                true => Vec::new(),
                false => self.list(repo, "/branches?").await?,
            };
            let branches = branches.into_iter().map(|branch| Branch {
                name: branch.name,
                commit: branch.commit.id,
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
            // The host leaves a gap for one that it cannot read.
            let found: Vec<Option<HostPullRequest>> =
                self.list(repo, "/pulls?state=open&sort=oldest").await?;
            let found = found.into_iter().flatten();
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
            let request = self.request(Method::GET, repo, &format!("/pulls/{number}"));
            let found: Result<HostPullRequest, _> = read(request, "the pull request").await;
            Ok(or_nothing(found)?.and_then(HostPullRequest::open))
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
            let request = self.request(Method::GET, repo, &path);
            let found: Result<Access, _> = read(request, "the user").await;
            let found = or_nothing(found).map_err(needs_admin)?;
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
            let path = format!("/compare/{branch}...{commit}?verification=false&files=false");
            let request = self.request(Method::GET, repo, &path);
            let found: Result<Comparison, _> = read(request, "the commit").await;
            Ok(or_nothing(found)?.is_some_and(|found| found.total_commits == 0))
        }
        .boxed()
    }

    fn product(&self) -> &'static str {
        "Forgejo"
    }

    fn resolve<'a>(
        &'a self,
        repo: &'a RepoRef,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Commit, HostError>> {
        async move {
            let encoded = encode_reference(reference)?;
            let path = format!("/git/commits/{encoded}?stat=false&verification=false&files=false");
            let request = self.request(Method::GET, repo, &path);
            let what = format!("the branch or commit \"{reference}\"");
            let found: Result<SingleCommit, _> = read(request, what).await;
            found
                .map(Into::into)
                .map_err(|error| or_not_found(error, reference))
        }
        .boxed()
    }

    /// Both accept a token as the password of any user.
    fn git_access<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<GitAccess, HostError>> {
        let token = self.token.clone();
        let access = GitAccess {
            url: format!("{}/{repo}.git", self.url),
            credentials: token.map(|token| ("nixsmith".into(), token)),
        };
        async move { Ok(access) }.boxed()
    }

    fn set_status<'a>(
        &'a self,
        repo: &'a RepoRef,
        commit: &'a str,
        status: &'a CommitStatus,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        async move {
            let path = format!("/statuses/{}", encode_reference(commit)?);
            let request = self.request(Method::POST, repo, &path);
            let sent = send(request.json(&status_body(status)), "the commit").await;
            sent.map(drop).map_err(needs_admin)
        }
        .boxed()
    }

    fn has_shared_webhook(&self) -> bool {
        false
    }
}

fn needs_admin(error: HostError) -> HostError {
    match error {
        HostError::Refused { status, .. } if status == StatusCode::FORBIDDEN => {
            HostError::NotAllowed(
                "the token needs the scope write:repository, and its user admin rights on the repo"
                    .into(),
            )
        }
        error => error,
    }
}

/// What a commit has that a branch does not.
#[derive(Deserialize)]
struct Comparison {
    total_commits: u64,
}

#[derive(Deserialize)]
struct Hook {
    id: i64,
    active: bool,
    events: Vec<String>,
    config: HookConfig,
    #[serde(default)]
    branch_filter: String,
}

#[derive(Deserialize)]
struct HookConfig {
    #[serde(default)]
    url: String,
    #[serde(default)]
    content_type: String,
}

impl Hook {
    fn is_as(&self, wanted: &WantedWebhook) -> bool {
        let has = |name| self.events.iter().any(|event| event == name);
        self.active
            && self.events.len() == events(wanted).count()
            && events(wanted).all(|(_, name)| has(name))
            && self.config.url == wanted.address
            && self.config.content_type == "json"
            && matches!(self.branch_filter.as_str(), "" | "*")
    }
}

#[derive(Deserialize)]
struct Repository {
    default_branch: String,
    empty: bool,
}

#[derive(Deserialize)]
struct HostBranch {
    name: String,
    commit: HostCommit,
}

#[derive(Deserialize)]
struct HostCommit {
    id: String,
}
