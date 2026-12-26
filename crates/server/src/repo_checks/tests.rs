use std::sync::atomic::Ordering;

use sqlx::{PgPool, query, query_scalar};
use tokio::time::timeout;

use super::*;
use crate::fake_host::{FakeHost, define_repos};

struct Test {
    checker: RepoChecker,
    checked: HashMap<i64, ServedRepo>,
    targets: Targets,
}

impl Test {
    async fn new(pool: &PgPool, host: Arc<FakeHost>, names: &[&str]) -> Self {
        let (database, targets) = define_repos(pool, host, names).await;
        Self {
            targets,
            checked: HashMap::new(),
            checker: RepoChecker {
                database,
                key: WebhookKey::new(&"k".repeat(32)).unwrap(),
                public_url: "https://nixsmith.example".into(),
                reports: Arc::default(),
            },
        }
    }

    async fn check(&mut self) {
        let result = self.checker.check(&self.targets, &mut self.checked).await;
        result.unwrap();
    }

    /// Status and reason of `Connected` and `WebhookReady`.
    fn conditions(&self, repo: &str) -> Vec<(bool, &'static str)> {
        let conditions = self.checker.reports.of(repo).into_iter();
        conditions.map(|c| (c.status, c.reason)).collect()
    }

    /// Gives the host's connection to every repo, like after a change of its settings.
    fn replace_host(&mut self, host: Arc<FakeHost>) {
        for repo in self.targets.repos.values_mut() {
            repo.host = host.clone();
        }
        self.targets.hosts.insert("git".into(), host);
    }
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_new_repo_gets_its_webhook_and_first_build(pool: PgPool) {
    let host = FakeHost::new("http://git");
    let mut test = Test::new(&pool, host.clone(), &["flake"]).await;
    test.check().await;
    assert_eq!(
        test.conditions("flake"),
        [(true, "Connected"), (true, "Ready")]
    );
    let id = test.targets.repos["flake"].id;
    let address = format!("https://nixsmith.example/webhooks/git/{id}");
    assert_eq!(host.wanted().address, address);
    // Only the default branch.
    assert_eq!(count(&pool, "SELECT count(*) FROM builds").await, 1);

    // Nothing is due, and later the webhook is known.
    *host.wanted.lock().unwrap() = None;
    test.check().await;
    assert!(host.wanted.lock().unwrap().is_none());
    query("UPDATE repos SET check_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    test.check().await;
    assert!(host.wanted().has_secret);
    assert_eq!(host.wanted().known_id.as_deref(), Some("1"));

    // Another rotation needs no waiting.
    test.targets
        .repos
        .get_mut("flake")
        .unwrap()
        .webhook_rotation = 1;
    test.check().await;
    assert!(!host.wanted().has_secret);
    assert_eq!(count(&pool, "SELECT count(*) FROM builds").await, 1);
}

#[sqlx::test(migrations = false)]
async fn a_check_ends_when_another_replica_leads(pool: PgPool) {
    let host = FakeHost::new("http://git");
    host.hangs.store(true, Ordering::Relaxed);
    let test = Test::new(&pool, host.clone(), &["flake"]).await;
    let (sender, targets) = watch::channel(Some(test.targets.clone()));
    let (_changes, changes) = broadcast::channel(1);
    let steps = async {
        host.asked.notified().await;
        sender.send_replace(None);
        host.given_up.notified().await;
        host.hangs.store(false, Ordering::Relaxed);
        sender.send_replace(Some(test.targets.clone()));
        test.checker.reports.changed().await;
    };
    tokio::select! {
        () = test.checker.run(targets, changes) => unreachable!("it only ends with the server"),
        done = timeout(Duration::from_secs(20), steps) => done.unwrap(),
    }
    let conditions = test.conditions("flake");
    assert_eq!(conditions, [(true, "Connected"), (true, "Ready")]);
}

#[sqlx::test(migrations = false)]
async fn problems_are_reported_and_tried_again_soon(pool: PgPool) {
    let host = FakeHost::new("http://git");
    host.is_down.store(true, Ordering::Relaxed);
    let mut test = Test::new(&pool, host.clone(), &["flake"]).await;
    test.check().await;
    let bad = (false, "BadCredentials");
    assert_eq!(test.conditions("flake"), [bad, bad]);
    let soon = "SELECT count(*) FROM repos WHERE check_at < now() + interval '2 minutes'";
    assert_eq!(count(&pool, soon).await, 1);
    host.is_down.store(false, Ordering::Relaxed);
    query("UPDATE repos SET check_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    test.check().await;
    assert_eq!(
        test.conditions("flake"),
        [(true, "Connected"), (true, "Ready")]
    );
    assert_eq!(count(&pool, soon).await, 0);
}

#[sqlx::test(migrations = false)]
async fn ids_of_another_server_are_not_used(pool: PgPool) {
    let old = FakeHost::new("http://old");
    let mut test = Test::new(&pool, old.clone(), &["flake"]).await;
    test.check().await;
    let new = FakeHost::new("http://new");
    test.replace_host(new.clone());
    test.check().await;
    assert_eq!(new.wanted().known_id, None);
    assert!(!new.wanted().has_secret);
    assert!(new.wanted().secret != old.wanted().secret);
    assert!(old.removed.lock().unwrap().is_empty());
}

#[sqlx::test(migrations = false)]
async fn repos_of_an_app_share_one_webhook(pool: PgPool) {
    let host = Arc::new(FakeHost {
        url: "http://git".into(),
        has_shared_webhook: true,
        ..FakeHost::default()
    });
    let mut test = Test::new(&pool, host.clone(), &["one", "two"]).await;
    test.check().await;
    assert_eq!(
        host.wanted().address,
        "https://nixsmith.example/webhooks/git"
    );
    assert_eq!(host.created.load(Ordering::Relaxed), 1);
    for repo in ["one", "two"] {
        assert_eq!(
            test.conditions(repo),
            [(true, "Connected"), (true, "Ready")]
        );
    }
}

#[sqlx::test(migrations = false)]
async fn pull_requests_are_found_without_their_event(pool: PgPool) {
    let host = FakeHost::new("http://git");
    host.hides_pull_requests.store(true, Ordering::Relaxed);
    let mut test = Test::new(&pool, host.clone(), &["flake"]).await;
    let repo = test.targets.repos.get_mut("flake").unwrap();
    repo.pull_requests.enabled = true;
    test.check().await;
    // Branches are built all the same.
    assert!(host.wanted().pull_requests);
    assert_eq!(count(&pool, "SELECT count(*) FROM builds").await, 1);
    let conditions = test.conditions("flake");
    assert_eq!(conditions, [(false, "NotAllowed"), (true, "Ready")]);
    let soon = "SELECT count(*) FROM repos WHERE check_at < now() + interval '2 minutes'";
    assert_eq!(count(&pool, soon).await, 1);

    host.hides_pull_requests.store(false, Ordering::Relaxed);
    query("UPDATE repos SET check_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    test.check().await;
    assert_eq!(count(&pool, "SELECT count(*) FROM builds").await, 2);
    assert!(test.conditions("flake").iter().all(|(status, _)| *status));
}

#[sqlx::test(migrations = false)]
async fn a_shared_webhook_asks_for_what_any_repo_needs(pool: PgPool) {
    let host = Arc::new(FakeHost {
        url: "http://git".into(),
        has_shared_webhook: true,
        ..FakeHost::default()
    });
    let mut test = Test::new(&pool, host.clone(), &["one", "two"]).await;
    test.check().await;
    assert!(!host.wanted().pull_requests);
    let repo = test.targets.repos.get_mut("two").unwrap();
    repo.pull_requests.enabled = true;
    test.check().await;
    assert!(host.wanted().pull_requests);
}

#[sqlx::test(migrations = false)]
async fn webhooks_of_removed_repos_go_away_or_are_given_up_after_a_day(pool: PgPool) {
    let host = FakeHost::new("http://git");
    let mut test = Test::new(&pool, host.clone(), &["flake"]).await;
    test.check().await;
    let database = test.checker.database.clone();
    database.sync_settings(&[], &[]).await.unwrap();
    test.targets.repos.clear();
    host.is_down.store(true, Ordering::Relaxed);
    let webhooks = "SELECT count(*) FROM webhooks";
    for _ in 0..2 {
        test.check().await;
    }
    // It waits before it tries again.
    assert_eq!(*host.removed.lock().unwrap(), ["1"]);
    assert_eq!(count(&pool, webhooks).await, 1);
    query("UPDATE repos SET inactive_since = now() - interval '25 hours'")
        .execute(&pool)
        .await
        .unwrap();
    query("UPDATE webhooks SET checked_at = now() - interval '2 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    test.check().await;
    assert_eq!(count(&pool, webhooks).await, 0);
}
