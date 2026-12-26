use nixsmith_core::{CacheName, CacheSettings, RepoSettings};
use nixsmith_store::{
    BranchHeads, BranchPush, Database, PushResult, ReadyWebhook, RunningPods, WantedBranch,
    WantedBuild,
};
use sqlx::{ConnectOptions, PgPool, query, query_as, query_scalar};

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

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
        };
        let repos = [repo];
        database.sync_settings(&[cache], &repos).await.unwrap();
        let id = database.repo_ids(&repos).await.unwrap()["repo"];
        Self { database, id }
    }

    async fn push(&self, id: &str, before: Option<&str>, commit: Option<&str>) -> PushResult {
        let push = BranchPush {
            git_host: "git",
            delivery: Some(id),
            repo: self.id,
            branch: "main",
            before,
            commit,
            message: Some("Change it\n\nBecause"),
            author: Some("alex"),
        };
        self.database.record_push(&push).await.unwrap()
    }

    async fn sync(&self, known: &BranchHeads, on_host: &[(&str, &str)]) -> bool {
        let on_host = heads(on_host);
        let sync = self.database.sync_branches(self.id, known, &on_host);
        sync.await.unwrap()
    }

    async fn heads(&self) -> BranchHeads {
        self.database.branch_heads(self.id).await.unwrap()
    }

    /// Commit and state, oldest first.
    async fn builds(&self) -> Vec<(String, String)> {
        query_as("SELECT commit_id, state FROM builds ORDER BY id")
            .fetch_all(self.database.pool())
            .await
            .unwrap()
    }

    /// As if the last push was a while ago.
    async fn wait(&self) {
        query("UPDATE build_refs SET moved_at = now() - interval '2 minutes'")
            .execute(self.database.pool())
            .await
            .unwrap();
    }
}

fn webhook(rotation: u32) -> ReadyWebhook<'static> {
    ReadyWebhook {
        host_id: "7",
        host_url: "https://git.example",
        rotation,
        secret_fingerprint: "print",
    }
}

fn heads(branches: &[(&str, &str)]) -> BranchHeads {
    let branches = branches.iter();
    branches
        .map(|(name, commit)| ((*name).into(), (*commit).into()))
        .collect()
}

#[sqlx::test(migrations = false)]
async fn every_push_starts_one_build(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    assert_eq!(repo.push("1", None, Some(A)).await, PushResult::Recorded);
    assert_eq!(repo.push("1", None, Some(A)).await, PushResult::Known);
    assert_eq!(repo.push("2", None, Some(A)).await, PushResult::Known);
    assert_eq!(repo.push("3", Some(A), Some(B)).await, PushResult::Recorded);
    assert_eq!(repo.builds().await.len(), 2);
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
    let superseded = repo.database.superseded_builds().await.unwrap();
    assert_eq!(superseded.len(), 1);
    assert!(superseded[0].is_replaced);
    let newer = superseded[0].build + 1;
    let build = repo.database.build_summary(newer, false).await;
    let build = build.unwrap().unwrap();
    assert_eq!(build.title.as_deref(), Some("Change it"));
    assert_eq!(build.refs[0].author.as_deref(), Some("alex"));
}

#[sqlx::test(migrations = false)]
async fn two_servers_with_the_same_event_start_one_build(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    let (first, second) =
        tokio::join!(repo.push("1", None, Some(A)), repo.push("1", None, Some(A)));
    let recorded = [first, second].map(|result| result == PushResult::Recorded);
    assert!(recorded[0] != recorded[1]);
    assert_eq!(repo.builds().await.len(), 1);
}

#[sqlx::test(migrations = false)]
async fn events_out_of_order_do_not_move_a_branch_back(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.push("1", None, Some(A)).await;
    assert_eq!(repo.push("3", Some(B), Some(C)).await, PushResult::Unclear);
    assert_eq!(repo.push("2", Some(A), Some(B)).await, PushResult::Recorded);
    assert_eq!(
        repo.push("1 again", None, Some(A)).await,
        PushResult::Unclear
    );
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
    repo.wait().await;
    assert!(repo.sync(&repo.heads().await, &[("main", C)]).await);
    assert_eq!(repo.heads().await, heads(&[("main", C)]));
}

#[sqlx::test(migrations = false)]
async fn a_deleted_branch_has_no_current_build(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.push("1", None, Some(A)).await;
    assert_eq!(repo.push("2", Some(A), None).await, PushResult::Recorded);
    assert_eq!(repo.heads().await, heads(&[]));
}

#[sqlx::test(migrations = false)]
async fn missed_pushes_are_found(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    let none = heads(&[]);
    assert!(repo.sync(&none, &[("main", A), ("old", B)]).await);
    assert_eq!(repo.builds().await.len(), 2);
    repo.wait().await;
    let known = repo.heads().await;
    assert!(repo.sync(&known, &[("main", C)]).await);
    assert_eq!(repo.heads().await, heads(&[("main", C)]));
    assert_eq!(repo.builds().await.len(), 3);
}

#[sqlx::test(migrations = false)]
async fn a_push_during_the_check_wins(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.push("1", None, Some(A)).await;
    // The host still answers with what was there before the push.
    let known = repo.heads().await;
    repo.push("2", Some(A), Some(B)).await;
    assert!(!repo.sync(&known, &[("main", A)]).await);
    assert!(!repo.sync(&repo.heads().await, &[("main", A)]).await);
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
}

#[sqlx::test(migrations = false)]
async fn starting_a_build_by_hand_does_not_move_a_branch_back(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    let start = async |known: Option<&str>, commit: &str| {
        let branch = WantedBranch {
            name: "main",
            known,
        };
        let wanted = WantedBuild {
            repo: repo.id,
            commit,
            message: None,
            branch: Some(branch),
            started_by: "Alex",
        };
        repo.database.start_build(&wanted).await.unwrap().unwrap()
    };
    repo.push("1", None, Some(A)).await;
    repo.wait().await;
    // The host was asked before this push, and answered with the commit before it.
    repo.push("2", Some(A), Some(B)).await;
    start(Some(A), A).await;
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
    // It can also answer with that for a moment after the push.
    start(Some(B), A).await;
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
    // What was started goes on all the same.
    assert_eq!(repo.database.superseded_builds().await.unwrap(), []);

    // A push whose event never arrived.
    repo.wait().await;
    start(Some(B), C).await;
    assert_eq!(repo.heads().await, heads(&[("main", C)]));
}

#[sqlx::test(migrations = false)]
async fn a_late_push_does_not_bring_a_deleted_branch_back(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    // The first event of a branch can also be about a later push.
    assert_eq!(repo.push("1", Some(C), Some(A)).await, PushResult::Recorded);
    assert_eq!(repo.push("3", Some(B), None).await, PushResult::Unclear);
    repo.wait().await;
    assert!(repo.sync(&repo.heads().await, &[]).await);
    assert_eq!(repo.push("2", Some(A), Some(B)).await, PushResult::Unclear);
    assert_eq!(repo.heads().await, heads(&[]));
    assert_eq!(repo.builds().await.len(), 1);
    // It is there again.
    assert_eq!(repo.push("4", None, Some(B)).await, PushResult::Recorded);
    assert_eq!(repo.heads().await, heads(&[("main", B)]));
}

#[sqlx::test(migrations = false)]
async fn a_cancelled_build_is_queued_again_when_its_branch_returns(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.push("1", None, Some(A)).await;
    repo.push("2", Some(A), Some(B)).await;
    for superseded in repo.database.superseded_builds().await.unwrap() {
        let database = &repo.database;
        let cancel = database.cancel_build(superseded.build, "moved on", RunningPods::Finish);
        cancel.await.unwrap();
    }
    assert_eq!(repo.builds().await[0], (A.into(), "cancelled".into()));
    assert_eq!(repo.push("3", Some(B), Some(A)).await, PushResult::Recorded);
    assert_eq!(repo.builds().await[0], (A.into(), "queued".into()));
    assert_eq!(repo.builds().await.len(), 2);
}

#[sqlx::test(migrations = false)]
async fn a_successful_build_is_checked_again_when_its_branch_returns(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.push("1", None, Some(A)).await;
    repo.push("2", Some(A), Some(B)).await;
    query("UPDATE builds SET state = 'succeeded', evaluated_at = now(), finished_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    // Clean-up keeps the results of a build that a branch is at.
    repo.wait().await;
    repo.sync(&repo.heads().await, &[("main", B), ("new", B)])
        .await;
    assert_eq!(repo.heads().await.len(), 2);
    assert_eq!(repo.builds().await[1], (B.into(), "succeeded".into()));
    repo.push("3", Some(B), Some(A)).await;
    assert_eq!(repo.builds().await[0], (A.into(), "building".into()));
    assert_eq!(repo.database.unplanned_builds().await.unwrap().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn pushes_to_a_removed_repo_do_nothing(pool: PgPool) {
    let repo = Repo::new(&pool).await;
    repo.database.sync_settings(&[], &[]).await.unwrap();
    assert_eq!(repo.push("1", None, Some(A)).await, PushResult::Known);
    let builds: i64 = query_scalar("SELECT count(*) FROM builds")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(builds, 0);
}

#[sqlx::test(migrations = false)]
async fn a_rotated_webhook_accepts_the_previous_secret_for_a_day(pool: PgPool) {
    let Repo { database, id } = Repo::new(&pool).await;
    let state = async || database.webhook("git", Some(id)).await.unwrap().unwrap();
    for rotation in [0, 0, 1, 1] {
        let ready = database
            .webhook_ready("git", Some(id), &webhook(rotation))
            .await;
        ready.unwrap();
    }
    assert_eq!(
        (state().await.rotation, state().await.previous_rotation),
        (1, Some(0))
    );
    query("UPDATE webhooks SET rotated_at = now() - interval '25 hours'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(state().await.previous_rotation, None);
    // All repos of GitHub share one, also when it is set up twice.
    for _ in 0..2 {
        let ready = database.webhook_ready("git", None, &webhook(0)).await;
        ready.unwrap();
    }
    let webhooks: i64 = query_scalar("SELECT count(*) FROM webhooks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(webhooks, 2);
}

#[sqlx::test(migrations = false)]
async fn webhooks_of_removed_repos_are_left_over(pool: PgPool) {
    let Repo { database, id } = Repo::new(&pool).await;
    let ready = database.webhook_ready("git", Some(id), &webhook(0)).await;
    ready.unwrap();
    assert_eq!(database.leftover_webhooks().await.unwrap(), []);
    database.sync_settings(&[], &[]).await.unwrap();
    let leftover = database.leftover_webhooks().await.unwrap();
    assert_eq!(
        (leftover[0].host_id.as_str(), leftover[0].is_old),
        ("7", false)
    );
    // Not again right after a failure.
    let failed = database.webhook_failed("git", Some(id), "unreachable");
    failed.await.unwrap();
    assert_eq!(database.leftover_webhooks().await.unwrap(), []);
    query("UPDATE repos SET inactive_since = now() - interval '25 hours'")
        .execute(&pool)
        .await
        .unwrap();
    query("UPDATE webhooks SET checked_at = now() - interval '2 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(database.leftover_webhooks().await.unwrap()[0].is_old);
    database.forget_webhook(id).await.unwrap();
    assert_eq!(database.leftover_webhooks().await.unwrap(), []);
}
