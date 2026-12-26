use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures::FutureExt;
use futures::future::BoxFuture;
use nixsmith_api::ServedRepo;
use nixsmith_core::{CacheName, CacheSettings, CommitStatus, PullRequestPolicy, RepoSettings};
use nixsmith_forge::{
    Branch, Commit, GitAccess, GitHost, Heads, HostError, PullRequest, RepoRef, WantedWebhook,
    WebhookKey,
};

use super::Server;

/// A git host with the branches `main` and `feature`, where only `alex` can write.
#[derive(Default)]
pub struct FakeHost {
    pub url: String,
    pub has_shared_webhook: bool,
    /// The open ones.
    pub pull_requests: Mutex<Vec<PullRequest>>,
    /// One of the open ones that the list leaves out.
    pub skipped: Mutex<Option<i64>>,
    /// Does not say who is on the team.
    pub is_silent: AtomicBool,
}

impl FakeHost {
    pub fn new(url: &str, has_shared_webhook: bool) -> Arc<Self> {
        Arc::new(Self {
            url: url.into(),
            has_shared_webhook,
            ..Self::default()
        })
    }
}

const MAIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const FEATURE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// An older one of `main`.
pub const OLD: &str = "dddddddddddddddddddddddddddddddddddddddd";

impl GitHost for FakeHost {
    fn url(&self) -> &str {
        &self.url
    }

    fn ensure_webhook<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _wanted: &'a WantedWebhook,
    ) -> BoxFuture<'a, Result<String, HostError>> {
        unreachable!("the API does not change webhooks")
    }

    fn remove_webhook<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _id: &'a str,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        unreachable!("the API does not change webhooks")
    }

    fn heads<'a>(&'a self, _repo: &'a RepoRef) -> BoxFuture<'a, Result<Heads, HostError>> {
        let branches = [("main", MAIN), ("feature", FEATURE)].map(|(name, commit)| Branch {
            name: name.into(),
            commit: commit.into(),
        });
        let heads = Heads {
            default_branch: "main".into(),
            branches: branches.into(),
        };
        async move { Ok(heads) }.boxed()
    }

    fn pull_requests<'a>(
        &'a self,
        _repo: &'a RepoRef,
    ) -> BoxFuture<'a, Result<Vec<PullRequest>, HostError>> {
        let mut open = self.pull_requests.lock().unwrap().clone();
        let skipped = *self.skipped.lock().unwrap();
        open.retain(|found| Some(found.number) != skipped);
        async move { Ok(open) }.boxed()
    }

    fn pull_request<'a>(
        &'a self,
        _repo: &'a RepoRef,
        number: i64,
    ) -> BoxFuture<'a, Result<Option<PullRequest>, HostError>> {
        let open = self.pull_requests.lock().unwrap();
        let found = open.iter().find(|found| found.number == number).cloned();
        async move { Ok(found) }.boxed()
    }

    fn can_write<'a>(
        &'a self,
        _repo: &'a RepoRef,
        user: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        let is_silent = self.is_silent.load(Ordering::Relaxed);
        let answer = match is_silent {
            true => Err(HostError::BadCredentials),
            false => Ok(user == "alex"),
        };
        async move { answer }.boxed()
    }

    fn is_on_branch<'a>(
        &'a self,
        _repo: &'a RepoRef,
        branch: &'a str,
        commit: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        async move { Ok(branch == "main" && [MAIN, OLD].contains(&commit)) }.boxed()
    }

    fn product(&self) -> &'static str {
        "Forgejo"
    }

    /// Also finds every full id, as if it was in a fork.
    fn resolve<'a>(
        &'a self,
        _repo: &'a RepoRef,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Commit, HostError>> {
        let id = match reference {
            id if id.len() == 40 => id.into(),
            unknown => {
                return async move { Err(HostError::NotFound(unknown.into())) }.boxed();
            }
        };
        let message = "Add a page\n\nIt was missing.".into();
        async move { Ok(Commit { id, message }) }.boxed()
    }

    fn git_access<'a>(&'a self, repo: &'a RepoRef) -> BoxFuture<'a, Result<GitAccess, HostError>> {
        let access = GitAccess {
            url: format!("{}/{repo}.git", self.url),
            credentials: Some(("nixsmith".into(), "host-token".into())),
        };
        async move { Ok(access) }.boxed()
    }

    fn set_status<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _commit: &'a str,
        _status: &'a CommitStatus,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        unreachable!("the API sends no statuses")
    }

    fn has_shared_webhook(&self) -> bool {
        self.has_shared_webhook
    }
}

pub fn webhook_key() -> WebhookKey {
    WebhookKey::new(&"k".repeat(32)).unwrap()
}

/// Defines the repo `owner/<name>` on the host `git`, with the results in the private cache.
pub async fn serve_repo(server: &Server, name: &str, host: Arc<FakeHost>) -> i64 {
    serve_repo_as(server, name, name, host).await
}

/// The same with another name for the resource.
pub async fn serve_repo_as(
    server: &Server,
    resource: &str,
    name: &str,
    host: Arc<FakeHost>,
) -> i64 {
    let caches = [("public", true), ("private", false)].map(|(name, public)| CacheSettings {
        name: CacheName(name.into()),
        public,
    });
    let repos = [RepoSettings {
        resource_name: resource.into(),
        git_host: "git".into(),
        owner: "owner".into(),
        name: name.into(),
        cache: CacheName("private".into()),
        public_read: false,
    }];
    let database = &server.database;
    database.sync_settings(&caches, &repos).await.unwrap();
    let id = database.repo_ids(&repos).await.unwrap()[resource];
    let served = ServedRepo {
        id,
        git_host: "git".into(),
        host,
        repo: RepoRef {
            owner: "owner".into(),
            name: name.into(),
        },
        branches: None,
        pull_requests: PullRequestPolicy {
            enabled: true,
            only_team: true,
            extra_authors: vec!["bot".into()],
            forks: false,
        },
        webhook_rotation: 0,
    };
    server
        .repos
        .send_replace([(resource.into(), served)].into());
    id
}
