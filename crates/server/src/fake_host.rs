//! A git host for tests.

use std::future::pending;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use futures::FutureExt;
use futures::future::BoxFuture;
use nixsmith_api::ServedRepo;
use nixsmith_core::{CacheName, CacheSettings, CommitStatus, PullRequestPolicy, RepoSettings};
use nixsmith_forge::{
    Branch, Commit, GitAccess, GitHost, Heads, HostError, PullRequest, RepoRef, WantedWebhook,
};
use nixsmith_store::Database;
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::Notify;

use crate::repo_checks::Targets;

pub const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
pub struct FakeHost {
    pub url: String,
    pub has_shared_webhook: bool,
    pub is_down: AtomicBool,
    /// Takes requests and never answers them.
    pub hangs: AtomicBool,
    /// Wakes a test when the host is asked for something.
    pub asked: Notify,
    /// The same when nobody waits for an answer any more.
    pub given_up: Arc<Notify>,
    /// Like an app without the permission to read them.
    pub hides_pull_requests: AtomicBool,
    pub created: AtomicU32,
    /// What it was last asked for.
    pub wanted: Mutex<Option<WantedWebhook>>,
    pub removed: Mutex<Vec<String>>,
    /// Those of all commits, in the order they came.
    pub statuses: Mutex<Vec<(String, CommitStatus)>>,
    /// What it says to the next status.
    pub refusal: Mutex<Option<HostError>>,
}

/// A request without an answer.
struct Hanging(Arc<Notify>);

impl Drop for Hanging {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

impl FakeHost {
    pub fn new(url: &str) -> Arc<Self> {
        Arc::new(Self {
            url: url.into(),
            ..Self::default()
        })
    }

    fn answer<T: Send + 'static>(&self, answer: T) -> BoxFuture<'static, Result<T, HostError>> {
        let is_down = self.is_down.load(Ordering::Relaxed);
        self.asked.notify_one();
        if self.hangs.load(Ordering::Relaxed) {
            let request = Hanging(self.given_up.clone());
            return async move {
                let _request = request;
                pending().await
            }
            .boxed();
        }
        async move {
            (!is_down)
                .then_some(answer)
                .ok_or(HostError::BadCredentials)
        }
        .boxed()
    }

    pub fn wanted(&self) -> WantedWebhook {
        self.wanted.lock().unwrap().clone().unwrap()
    }
}

impl GitHost for FakeHost {
    fn url(&self) -> &str {
        &self.url
    }

    fn ensure_webhook<'a>(
        &'a self,
        _repo: &'a RepoRef,
        wanted: &'a WantedWebhook,
    ) -> BoxFuture<'a, Result<String, HostError>> {
        *self.wanted.lock().unwrap() = Some(wanted.clone());
        if !wanted.has_secret {
            self.created.fetch_add(1, Ordering::Relaxed);
        }
        self.answer(self.created.load(Ordering::Relaxed).to_string())
    }

    fn remove_webhook<'a>(
        &'a self,
        _repo: &'a RepoRef,
        id: &'a str,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        self.removed.lock().unwrap().push(id.into());
        self.answer(())
    }

    fn heads<'a>(&'a self, _repo: &'a RepoRef) -> BoxFuture<'a, Result<Heads, HostError>> {
        let branch = |name: &str| Branch {
            name: name.into(),
            commit: COMMIT.into(),
        };
        self.answer(Heads {
            default_branch: "main".into(),
            branches: vec![branch("main"), branch("other")],
        })
    }

    fn pull_requests<'a>(
        &'a self,
        _repo: &'a RepoRef,
    ) -> BoxFuture<'a, Result<Vec<PullRequest>, HostError>> {
        if self.hides_pull_requests.load(Ordering::Relaxed) {
            return async { Err(HostError::NotAllowed("Pull requests: read".into())) }.boxed();
        }
        self.answer(vec![PullRequest {
            number: 1,
            title: "Change it".into(),
            author: Some("alex".into()),
            commit: "b".repeat(40),
            target_branch: "main".into(),
            is_from_fork: false,
        }])
    }

    fn pull_request<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _number: i64,
    ) -> BoxFuture<'a, Result<Option<PullRequest>, HostError>> {
        unreachable!("the checks ask for all of them")
    }

    fn can_write<'a>(
        &'a self,
        _repo: &'a RepoRef,
        user: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        self.answer(user == "alex")
    }

    fn is_on_branch<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _branch: &'a str,
        _commit: &'a str,
    ) -> BoxFuture<'a, Result<bool, HostError>> {
        unreachable!("the checks start no builds")
    }

    fn product(&self) -> &'static str {
        unreachable!("the checks show nothing")
    }

    fn resolve<'a>(
        &'a self,
        _repo: &'a RepoRef,
        _reference: &'a str,
    ) -> BoxFuture<'a, Result<Commit, HostError>> {
        unreachable!("the checks start no builds")
    }

    fn git_access<'a>(&'a self, _repo: &'a RepoRef) -> BoxFuture<'a, Result<GitAccess, HostError>> {
        unreachable!("the checks read no sources")
    }

    fn set_status<'a>(
        &'a self,
        _repo: &'a RepoRef,
        commit: &'a str,
        status: &'a CommitStatus,
    ) -> BoxFuture<'a, Result<(), HostError>> {
        if let Some(error) = self.refusal.lock().unwrap().take() {
            return async move { Err(error) }.boxed();
        }
        let mut statuses = self.statuses.lock().unwrap();
        statuses.push((commit.into(), status.clone()));
        self.answer(())
    }

    fn has_shared_webhook(&self) -> bool {
        self.has_shared_webhook
    }
}

/// Defines repos on the host `git`, whose pull requests are not built.
pub async fn define_repos(
    pool: &PgPool,
    host: Arc<FakeHost>,
    names: &[&str],
) -> (Database, Targets) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let database = Database::connect(&url).await.unwrap();
    let cache = CacheSettings {
        name: CacheName("main".into()),
        public: false,
    };
    let settings = names.iter().map(|name| RepoSettings {
        resource_name: (*name).into(),
        git_host: "git".into(),
        owner: "owner".into(),
        name: (*name).into(),
        cache: cache.name.clone(),
        public_read: false,
    });
    let settings: Vec<_> = settings.collect();
    database.sync_settings(&[cache], &settings).await.unwrap();
    let ids = database.repo_ids(&settings).await.unwrap();
    let repos = ids.into_iter().map(|(name, id)| {
        let repo = ServedRepo {
            id,
            git_host: "git".into(),
            host: host.clone(),
            repo: RepoRef {
                owner: "owner".into(),
                name: name.clone(),
            },
            branches: None,
            pull_requests: PullRequestPolicy {
                enabled: false,
                only_team: true,
                extra_authors: vec![],
                forks: false,
            },
            webhook_rotation: 0,
        };
        (name, repo)
    });
    let targets = Targets {
        repos: repos.collect(),
        hosts: [("git".into(), host.clone() as Arc<dyn GitHost>)].into(),
    };
    (database, targets)
}
