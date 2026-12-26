//! Which pull requests are built, and as what.

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use nixsmith_api::sync_pull_requests;
use nixsmith_core::PullRequestPolicy;
use nixsmith_forge::PullRequest;
use nixsmith_store::RunningPods;
use sqlx::{PgPool, query, query_as};
use support::Server;
use support::git_host::{FakeHost, serve_repo};

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const TRUSTED: &str = "trusted";
const UNTRUSTED: &str = "untrusted";
const NO_FORKS: &str = "Pull requests from forks are not built";
const NOT_ON_TEAM: &str = "The author is not part of the team";

/// Number, commit, trust, state and reason of the build that a pull request is at.
type Row = (String, String, String, String, Option<String>);

struct Test {
    server: Server,
    host: Arc<FakeHost>,
}

impl Test {
    async fn new(pool: PgPool) -> Self {
        let server = Server::start(pool).await;
        let host = FakeHost::new("http://git", false);
        serve_repo(&server, "flake", host.clone()).await;
        Self { server, host }
    }

    /// Opens a pull request, or gives it another commit.
    fn open(&self, number: i64, author: &str, commit: &str, is_from_fork: bool) {
        self.close(number);
        self.host.pull_requests.lock().unwrap().push(PullRequest {
            number,
            title: format!("Change {number}"),
            author: Some(author.into()),
            commit: commit.into(),
            target_branch: "main".into(),
            is_from_fork,
        });
    }

    fn close(&self, number: i64) {
        let mut open = self.host.pull_requests.lock().unwrap();
        open.retain(|found| found.number != number);
    }

    fn change_policy(&self, change: impl FnOnce(&mut PullRequestPolicy)) {
        self.server
            .repos
            .send_modify(|repos| change(&mut repos.get_mut("flake").unwrap().pull_requests));
    }

    /// As the regular check does, a while after the last change.
    async fn sync(&self) -> bool {
        self.run("UPDATE build_refs SET moved_at = now() - interval '2 minutes'")
            .await;
        self.sync_at_once().await
    }

    async fn sync_at_once(&self) -> bool {
        let repo = self.server.repos.borrow()["flake"].clone();
        sync_pull_requests(&self.server.database, &repo)
            .await
            .unwrap()
    }

    async fn run(&self, sql: &'static str) {
        query(sql).execute(&self.server.pool).await.unwrap();
    }

    async fn rows(&self) -> Vec<Row> {
        query_as(
            "SELECT name, commit_id,
                 CASE WHEN pull_request IS NULL THEN 'trusted' ELSE 'untrusted' END, state, reason
             FROM build_refs JOIN builds ON builds.id = build_id JOIN scopes ON scopes.id = scope_id
             WHERE is_current AND kind = 'pull_request' ORDER BY name",
        )
        .fetch_all(&self.server.pool)
        .await
        .unwrap()
    }

    /// Trust, state and reason of the only pull request.
    async fn only(&self) -> (String, String, String) {
        let [(_, _, trust, state, reason)] = self.rows().await.try_into().unwrap();
        (trust, state, reason.unwrap_or_default())
    }
}

fn row(trust: &str, state: &str, reason: &str) -> (String, String, String) {
    (trust.into(), state.into(), reason.into())
}

#[sqlx::test(migrations = false)]
async fn by_default_only_the_team_starts_builds(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "alex", A, false);
    test.open(2, "stranger", A, false);
    test.open(3, "stranger", B, true);
    test.open(4, "alex", B, true);
    test.open(5, "bot", B, false);
    assert!(test.sync().await);
    let expected = [
        ("1", A, TRUSTED, "queued", None),
        ("2", A, UNTRUSTED, "not_allowed", Some(NOT_ON_TEAM)),
        ("3", B, UNTRUSTED, "not_allowed", Some(NO_FORKS)),
        ("4", B, UNTRUSTED, "not_allowed", Some(NO_FORKS)),
        ("5", B, TRUSTED, "queued", None),
    ];
    let expected = expected.map(|(number, commit, trust, state, reason)| {
        let reason = reason.map(Into::into);
        let [number, commit, trust, state] = [number, commit, trust, state].map(Into::into);
        (number, commit, trust, state, reason)
    });
    assert_eq!(test.rows().await, expected);
    // Only these two can get a pod.
    let waiting = test.server.database.waiting_evaluations().await.unwrap();
    assert_eq!(waiting.len(), 2);
}

#[sqlx::test(migrations = false)]
async fn a_fork_is_untrusted_whoever_the_author_is(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.forks = true);
    test.open(1, "alex", A, true);
    test.open(2, "bot", A, true);
    test.open(3, "stranger", A, true);
    test.sync().await;
    let rows = test.rows().await;
    let rows: Vec<_> = rows.iter().map(|row| (&*row.2, &*row.3)).collect();
    let queued = (UNTRUSTED, "queued");
    assert_eq!(rows, [queued, queued, (UNTRUSTED, "not_allowed")]);
    // The same commit is built for each, since they share nothing.
    let waiting = test.server.database.waiting_evaluations().await.unwrap();
    assert_eq!(waiting.len(), 2);
}

#[sqlx::test(migrations = false)]
async fn what_is_refused_never_stands_in_the_way_of_a_trusted_build(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "stranger", A, true);
    test.sync().await;
    // Someone on the team merges it.
    test.open(2, "alex", A, false);
    test.sync().await;
    let states: Vec<_> = test.rows().await.into_iter().map(|row| row.3).collect();
    assert_eq!(states, ["not_allowed", "queued"]);
}

#[sqlx::test(migrations = false)]
async fn a_fork_with_a_commit_of_the_repo_uses_its_build(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.forks = true);
    test.open(1, "alex", A, false);
    test.sync().await;
    test.open(2, "alex", A, true);
    test.sync().await;
    let builds: Vec<_> = test.rows().await.into_iter().map(|row| row.2).collect();
    assert_eq!(builds, [TRUSTED, TRUSTED]);

    // But it does not start one again.
    test.run("UPDATE builds SET state = 'cancelled', finished_at = now()")
        .await;
    test.open(3, "alex", A, true);
    test.sync().await;
    let last = test.rows().await.pop().unwrap();
    assert_eq!((&*last.2, &*last.3), (UNTRUSTED, "queued"));
    assert_eq!(test.rows().await[0].3, "cancelled");
}

#[sqlx::test(migrations = false)]
async fn without_an_answer_nothing_is_built_and_it_is_tried_again(pool: PgPool) {
    let test = Test::new(pool).await;
    test.host.is_silent.store(true, Ordering::Relaxed);
    test.open(1, "alex", A, false);
    assert!(!test.sync().await);
    let (_, state, reason) = test.only().await;
    assert_eq!(state, "not_allowed");
    assert!(reason.contains("asks again soon"), "{reason}");
    test.host.is_silent.store(false, Ordering::Relaxed);
    assert!(test.sync().await);
    assert_eq!(test.only().await, row(TRUSTED, "queued", ""));
}

#[sqlx::test(migrations = false)]
async fn every_new_commit_is_checked_again(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "bot", A, false);
    test.sync().await;
    assert_eq!(test.only().await, row(TRUSTED, "queued", ""));
    test.run("UPDATE builds SET state = 'succeeded', finished_at = now()")
        .await;
    test.change_policy(|policy| policy.extra_authors.clear());
    // What was built stays as it is.
    test.sync().await;
    assert_eq!(test.only().await, row(TRUSTED, "succeeded", ""));
    test.open(1, "bot", B, false);
    test.sync().await;
    let expected = row(UNTRUSTED, "not_allowed", NOT_ON_TEAM);
    assert_eq!(test.only().await, expected);
}

#[sqlx::test(migrations = false)]
async fn stricter_settings_stop_a_running_build(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.forks = true);
    test.open(1, "alex", A, true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "queued", ""));
    test.change_policy(|policy| policy.forks = false);
    test.sync().await;
    let refused = row(UNTRUSTED, "not_allowed", NO_FORKS);
    assert_eq!(test.only().await, refused);
    test.change_policy(|policy| policy.forks = true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "queued", ""));
    // Then none is open any more, as far as Nixsmith cares.
    test.change_policy(|policy| policy.enabled = false);
    assert!(test.sync().await);
    assert_eq!(test.rows().await, []);
}

#[sqlx::test(migrations = false)]
async fn who_may_not_start_builds_any_more_loses_the_running_one(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.only_team = false);
    test.open(1, "stranger", A, false);
    test.open(2, "bot", B, false);
    test.sync().await;
    assert!(test.rows().await.iter().all(|row| row.3 == "queued"));

    // Until the git host answers, both go on.
    test.change_policy(|policy| {
        policy.only_team = true;
        policy.extra_authors.clear();
    });
    test.host.is_silent.store(true, Ordering::Relaxed);
    assert!(!test.sync().await);
    assert!(test.rows().await.iter().all(|row| row.3 == "queued"));

    test.host.is_silent.store(false, Ordering::Relaxed);
    assert!(test.sync().await);
    for (_, _, trust, state, reason) in test.rows().await {
        let found = (trust, state, reason.unwrap_or_default());
        assert_eq!(found, row(UNTRUSTED, "not_allowed", NOT_ON_TEAM));
    }
    let superseded = test.server.database.superseded_builds().await.unwrap();
    assert_eq!(superseded.len(), 2);
    for build in superseded {
        assert!(build.is_refused);
        assert_eq!(build.pods, RunningPods::Stop);
    }
}

#[sqlx::test(migrations = false)]
async fn a_build_that_someone_cancelled_stays_cancelled(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "alex", A, false);
    test.sync().await;
    let database = &test.server.database;
    let build = database.waiting_evaluations().await.unwrap()[0].build;
    let cancel = database.cancel_build(build, "Cancelled by Alex", RunningPods::Stop);
    cancel.await.unwrap();
    test.sync().await;
    let expected = row(TRUSTED, "cancelled", "Cancelled by Alex");
    assert_eq!(test.only().await, expected);
}

#[sqlx::test(migrations = false)]
async fn closing_one_stops_its_build(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.forks = true);
    test.open(1, "alex", A, true);
    test.open(2, "alex", B, false);
    test.sync().await;
    test.close(1);
    test.close(2);
    test.sync().await;
    assert_eq!(test.rows().await, []);
    let database = &test.server.database;
    let superseded = database.superseded_builds().await.unwrap();
    assert!(superseded.iter().all(|build| !build.is_replaced));
    // Nobody can use the results of the first one.
    let pods: Vec<_> = superseded.iter().map(|build| build.pods).collect();
    assert_eq!(pods, [RunningPods::Stop, RunningPods::Finish]);

    // It is built after all when it is opened again.
    for build in superseded {
        let cancel = database.cancel_build(build.build, "closed", build.pods);
        cancel.await.unwrap();
    }
    test.open(1, "alex", A, true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "queued", ""));
}

#[sqlx::test(migrations = false)]
async fn a_reopened_one_is_built_again(pool: PgPool) {
    let test = Test::new(pool).await;
    test.change_policy(|policy| policy.forks = true);
    let finish = "UPDATE builds SET state = 'succeeded', evaluated_at = now(), finished_at = now()";
    test.open(1, "alex", A, true);
    test.sync().await;
    test.run(finish).await;
    test.open(1, "alex", B, true);
    test.sync().await;
    test.run(finish).await;
    // While it is open, it only has to be checked which results are still there.
    test.open(1, "alex", A, true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "building", ""));
    test.run(finish).await;

    test.close(1);
    test.sync().await;
    test.open(1, "alex", A, true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "queued", ""));
    // The same goes for its other commits, also later.
    test.open(1, "alex", B, true);
    test.sync().await;
    assert_eq!(test.only().await, row(UNTRUSTED, "queued", ""));
    let waiting = test.server.database.waiting_evaluations().await.unwrap();
    assert_eq!(waiting.len(), 2);
}

#[sqlx::test(migrations = false)]
async fn a_reopened_trusted_one_is_checked_again(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "alex", A, false);
    test.sync().await;
    test.run("UPDATE builds SET state = 'succeeded', evaluated_at = now(), finished_at = now()")
        .await;
    test.open(2, "alex", A, false);
    test.sync().await;
    assert!(test.rows().await.iter().all(|row| row.3 == "succeeded"));
    test.close(1);
    test.close(2);
    test.sync().await;
    test.open(1, "alex", A, false);
    test.sync().await;
    assert_eq!(test.only().await, row(TRUSTED, "building", ""));
}

#[sqlx::test(migrations = false)]
async fn one_that_is_only_missing_in_the_list_stays_open(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "alex", A, false);
    test.open(2, "alex", B, false);
    test.sync().await;
    *test.host.skipped.lock().unwrap() = Some(2);
    test.close(1);
    assert!(test.sync().await);
    let expected = (B.into(), "queued".into());
    let rows = test.rows().await;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].1.clone(), rows[0].3.clone()), expected);
    // Its new commit is not missed either.
    let new = "3".repeat(40);
    test.open(2, "alex", &new, false);
    assert!(test.sync().await);
    assert_eq!(test.rows().await[0].1, new);
}

#[sqlx::test(migrations = false)]
async fn a_list_that_may_be_too_old_moves_nothing_back(pool: PgPool) {
    let test = Test::new(pool).await;
    test.open(1, "alex", A, false);
    assert!(test.sync_at_once().await);
    test.open(1, "alex", B, false);
    assert!(!test.sync_at_once().await);
    assert_eq!(test.rows().await[0].1, A);
    test.close(1);
    assert!(!test.sync_at_once().await);
    assert_eq!(test.rows().await.len(), 1);
}
