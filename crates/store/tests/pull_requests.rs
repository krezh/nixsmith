use nixsmith_core::{CacheName, CacheSettings, PullRequestVerdict, RepoSettings, TrustLevel};
use nixsmith_store::{Database, DecidedPullRequest, PushResult};
use sqlx::{ConnectOptions, PgPool, query_scalar};

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TRUSTED: PullRequestVerdict = PullRequestVerdict::Allowed(TrustLevel::Trusted);
const UNTRUSTED: PullRequestVerdict = PullRequestVerdict::Allowed(TrustLevel::Untrusted);

struct Repo {
    database: Database,
    id: i64,
}

impl Repo {
    async fn new(pool: &PgPool) -> Self {
        let url = pool.connect_options().to_url_lossy().to_string();
        let database = Database::connect(&url).await.unwrap();
        let cache = CacheSettings {
            name: CacheName("main".into()),
            public: false,
        };
        let repo = RepoSettings {
            resource_name: "repo".into(),
            git_host: "git".into(),
            owner: "owner".into(),
            name: "name".into(),
            cache: cache.name.clone(),
            public_read: false,
            accept_flake_config: false,
        };
        let repos = [repo];
        database.sync_settings(&[cache], &repos).await.unwrap();
        let id = database.repo_ids(&repos).await.unwrap()["repo"];
        Self { database, id }
    }

    /// Records pull request 7.
    async fn record(
        &self,
        known: Option<i64>,
        commit: &str,
        verdict: PullRequestVerdict,
    ) -> PushResult {
        let wanted = DecidedPullRequest {
            title: "Change it",
            author: Some("alex"),
            commit,
            target_branch: "main",
            verdict,
        };
        let recorded = self
            .database
            .record_pull_request(self.id, 7, known, Some(&wanted));
        recorded.await.unwrap()
    }

    /// The build that the pull request is at, with its commit.
    async fn current(&self) -> (i64, String) {
        let known = self.database.known_pull_requests(self.id).await.unwrap();
        (known[&7].build, known[&7].commit.clone())
    }
}

#[sqlx::test(migrations = false)]
async fn a_decision_about_an_older_commit_changes_nothing(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    assert_eq!(repo.record(None, A, TRUSTED).await, PushResult::Recorded);
    let (first, _) = repo.current().await;
    assert_eq!(repo.record(None, B, TRUSTED).await, PushResult::Unclear);
    let newer = repo.record(Some(first), B, UNTRUSTED).await;
    assert_eq!(newer, PushResult::Recorded);
    // This one was decided while the pull request was still at its first commit.
    assert_eq!(
        repo.record(Some(first), A, TRUSTED).await,
        PushResult::Unclear
    );
    let closed = repo
        .database
        .record_pull_request(repo.id, 7, Some(first), None);
    assert_eq!(closed.await.unwrap(), PushResult::Unclear);
    assert_eq!(repo.current().await.1, B);
}

#[sqlx::test(migrations = false)]
async fn two_servers_start_one_build(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    let (first, second) = tokio::join!(
        repo.record(None, A, UNTRUSTED),
        repo.record(None, A, UNTRUSTED)
    );
    assert_ne!(first, second);
    let builds: i64 = query_scalar("SELECT count(*) FROM builds")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(builds, 1);
}

#[sqlx::test(migrations = false)]
async fn a_refused_build_cannot_be_started_by_hand(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    let refused = PullRequestVerdict::Refused("not on the team".into());
    repo.record(None, A, refused).await;
    let (build, _) = repo.current().await;
    assert!(!repo.database.retry_build(build, "alex").await.unwrap());
    assert!(
        repo.database
            .waiting_evaluations()
            .await
            .unwrap()
            .is_empty()
    );
}
