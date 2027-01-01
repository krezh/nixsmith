use std::sync::atomic::Ordering;

use nixsmith_core::{CommitStatus, StatusState};
use sqlx::{PgPool, query, query_scalar};

use super::*;
use crate::fake_host::{COMMIT, FakeHost, define_repos};

struct Test {
    pool: PgPool,
    host: Arc<FakeHost>,
    sender: StatusSender,
    targets: Targets,
    paused: HashMap<String, Instant>,
}

impl Test {
    async fn new(pool: PgPool) -> Self {
        let host = FakeHost::new("http://git");
        let (database, targets) = define_repos(&pool, host.clone(), &["flake"]).await;
        Self {
            pool,
            host,
            targets,
            paused: HashMap::new(),
            sender: StatusSender {
                database,
                public_url: "https://nixsmith.example".into(),
                reports: Arc::default(),
            },
        }
    }

    async fn run(&self, sql: &'static str) {
        query(sql).execute(&self.pool).await.unwrap();
    }

    /// Adds a build of the same commit, for a pull request or else a trusted one.
    async fn build(&self, pull_request: Option<i64>, state: &str) -> i64 {
        let scope: i64 = query_scalar(
            "INSERT INTO scopes (cache_id, repo_id, pull_request)
             SELECT caches.id, CASE WHEN $1::bigint IS NOT NULL THEN repos.id END, $1
             FROM caches, repos
             ON CONFLICT (cache_id, repo_id, pull_request) DO UPDATE SET cache_id = scopes.cache_id
             RETURNING id",
        )
        .bind(pull_request)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        query_scalar(
            "INSERT INTO builds (repo_id, scope_id, commit_id, state, finished_at)
             SELECT id, $1, $2, $3, CASE WHEN $3 = 'not_allowed' THEN now() END FROM repos
             RETURNING id",
        )
        .bind(scope)
        .bind(COMMIT)
        .bind(state)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// Adds outputs that failed before anything was built for them.
    async fn fail_outputs(&self, build: i64, count: i32) {
        query(
            "INSERT INTO outputs (build_id, attribute, system, state, reason)
             SELECT $1, 'checks.x86_64-linux.' || chr(96 + number), 'x86_64-linux', 'failed', 'bad'
             FROM generate_series(1, $2) AS number",
        )
        .bind(build)
        .bind(count)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// Returns how long the sender waits if nothing changes.
    async fn send(&mut self) -> Option<Duration> {
        loop {
            let next = self.sender.send(&self.targets, &mut self.paused).await;
            let next = next.unwrap()?;
            let wait = next.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                return Some(wait);
            }
        }
    }

    /// What the host was told since the last time.
    fn told(&self) -> Vec<CommitStatus> {
        let statuses = std::mem::take(&mut *self.host.statuses.lock().unwrap());
        let statuses = statuses.into_iter().map(|(commit, status)| {
            assert_eq!(commit, COMMIT);
            status
        });
        statuses.collect()
    }

    fn overall(&self) -> (StatusState, String) {
        let [status] = self.told().try_into().unwrap();
        assert_eq!(status.context(), "nixsmith");
        (status.state, status.description)
    }

    fn condition(&self) -> (bool, &'static str) {
        let [condition] = self.sender.reports.of("flake").try_into().unwrap();
        assert_eq!(condition.type_, "StatusesSent");
        (condition.status, condition.reason)
    }
}

fn is_about(wait: Option<Duration>, seconds: u64) -> bool {
    let seconds = Duration::from_secs(seconds);
    wait.is_some_and(|wait| wait <= seconds && wait > seconds / 2)
}

#[sqlx::test(migrations = false)]
async fn a_build_is_reported_from_start_to_end(pool: PgPool) {
    let mut test = Test::new(pool).await;
    let build = test.build(None, "queued").await;
    assert_eq!(test.send().await, None);
    let waiting = (StatusState::Pending, "Waiting for a free pod".into());
    assert_eq!(test.overall(), waiting);
    assert_eq!(test.condition(), (true, "Sent"));
    assert_eq!(test.send().await, None);
    assert_eq!(test.told(), []);

    // Not at once, since more may follow.
    test.fail_outputs(build, 1).await;
    test.run("UPDATE builds SET state = 'building'").await;
    assert!(is_about(test.send().await, 10));
    assert_eq!(test.told(), []);

    // The end does not wait.
    test.run("UPDATE builds SET state = 'failed', finished_at = now()")
        .await;
    assert_eq!(test.send().await, None);
    let [overall, output] = test.told().try_into().unwrap();
    assert_eq!(overall.state, StatusState::Failure);
    assert_eq!(overall.description, "a failed");
    assert_eq!(output.context(), "nixsmith: checks.x86_64-linux.a");
    assert_eq!(
        (output.state, output.description.as_str()),
        (StatusState::Failure, "Bad")
    );

    // A retry that works.
    test.run("UPDATE outputs SET state = 'skipped'").await;
    test.run("UPDATE builds SET state = 'succeeded'").await;
    test.send().await;
    let states: Vec<_> = test.told().iter().map(|status| status.state).collect();
    assert_eq!(states, [StatusState::Success; 2]);
}

#[sqlx::test(migrations = false)]
async fn outputs_that_fail_during_a_build_are_reported_early(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "building").await;
    test.run(
        "INSERT INTO derivations (path, name, system)
         VALUES (repeat('a', 32) || '-hello.drv','hello', 'x86_64-linux')",
    )
    .await;
    test.run(
        "INSERT INTO outputs (build_id, attribute, system, derivation_id)
         SELECT builds.id, 'hello', 'x86_64-linux', derivations.id FROM builds, derivations",
    )
    .await;
    test.send().await;
    assert_eq!(test.told().len(), 1);
    test.run("UPDATE outputs SET state = 'building'").await;
    assert_eq!(test.send().await, None);
    test.run("UPDATE outputs SET state = 'failed'").await;
    assert!(is_about(test.send().await, 10));
    test.run("UPDATE status_updates SET tried_at = now() - interval '10 seconds'")
        .await;
    test.send().await;
    let [output] = test.told().try_into().unwrap();
    assert!(output.url.ends_with("/logs?output=hello"), "{}", output.url);
}

#[sqlx::test(migrations = false)]
async fn what_has_to_be_built_is_named_once_the_caches_are_asked(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "building").await;
    test.run(
        "INSERT INTO derivations (path, name, system)
         SELECT repeat(name, 32) || '-' || name || '.drv', name, 'x86_64-linux'
         FROM unnest('{a,b,c}'::text[]) AS name",
    )
    .await;
    test.run(
        "INSERT INTO outputs (build_id, attribute, system, derivation_id)
         SELECT builds.id, CASE name WHEN 'c' THEN 'nixosConfigurations.c' ELSE name END,
             'x86_64-linux', derivations.id FROM builds, derivations",
    )
    .await;
    test.send().await;
    let asking = (StatusState::Pending, "Building 3 outputs".into());
    assert_eq!(test.overall(), asking);

    test.run("UPDATE outputs SET state = 'succeeded', was_in_cache = true WHERE attribute = 'a'")
        .await;
    test.run("UPDATE builds SET planned_at = now()").await;
    test.run("UPDATE status_updates SET tried_at = now() - interval '10 seconds'")
        .await;
    test.send().await;
    let expected = "Building c and b, 1 from the cache";
    assert_eq!(test.overall(), (StatusState::Pending, expected.into()));

    test.run("UPDATE outputs SET state = 'succeeded'").await;
    test.run(
        "UPDATE builds SET state = 'succeeded', finished_at = created_at + interval '2 minutes'",
    )
    .await;
    test.send().await;
    let expected = "Built c and b in 2 min, 1 from the cache";
    assert_eq!(test.overall(), (StatusState::Success, expected.into()));
}

#[sqlx::test(migrations = false)]
async fn only_some_of_many_failures_get_a_status(pool: PgPool) {
    let mut test = Test::new(pool).await;
    let build = test.build(None, "building").await;
    test.fail_outputs(build, 25).await;
    test.run("UPDATE builds SET state = 'failed', finished_at = now()")
        .await;
    test.send().await;
    let told = test.told();
    assert_eq!(told.len(), 1 + usize::from(MAX_FAILURES));
    let expected = "a, b and 23 more failed, 5 of them not listed here";
    assert_eq!(told[0].description, expected);
}

#[sqlx::test(migrations = false)]
async fn a_refused_status_is_sent_again_later(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "queued").await;
    test.host.is_down.store(true, Ordering::Relaxed);
    assert!(is_about(test.send().await, 10));
    assert_eq!(test.condition(), (false, "BadCredentials"));
    test.run("UPDATE status_updates SET tried_at = now() - interval '10 seconds'")
        .await;
    assert!(is_about(test.send().await, 20));
    test.told();

    test.host.is_down.store(false, Ordering::Relaxed);
    test.run("UPDATE status_updates SET tried_at = now() - interval '20 seconds'")
        .await;
    assert_eq!(test.send().await, None);
    assert_eq!(test.overall().0, StatusState::Pending);
    assert_eq!(test.condition(), (true, "Sent"));
}

#[sqlx::test(migrations = false)]
async fn what_is_never_accepted_is_given_up(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "queued").await;
    test.host.is_down.store(true, Ordering::Relaxed);
    test.send().await;
    test.run("UPDATE status_updates SET changed_at = now() - interval '25 hours'")
        .await;
    assert_eq!(test.send().await, None);
}

#[sqlx::test(migrations = false)]
async fn a_busy_host_is_left_alone(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "queued").await;
    let wait = Duration::from_secs(300);
    *test.host.refusal.lock().unwrap() = Some(HostError::Busy(wait));
    assert!(is_about(test.send().await, 300));
    assert_eq!(test.condition(), (false, "Busy"));
    assert!(is_about(test.send().await, 300));
    assert_eq!(test.told(), []);
    test.paused.clear();
    test.send().await;
    assert_eq!(test.overall().0, StatusState::Pending);
}

#[sqlx::test(migrations = false)]
async fn a_pull_request_cannot_replace_the_result_of_a_commit(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(Some(1), "building").await;
    test.send().await;
    let reading = (StatusState::Pending, "Evaluating the flake".to_owned());
    assert_eq!(test.overall(), reading);
    // Someone else opens another one with the same commit.
    test.build(Some(2), "not_allowed").await;
    test.send().await;
    assert_eq!(test.told(), []);
    // Now it is on a branch too.
    test.build(None, "queued").await;
    test.run("UPDATE status_updates SET tried_at = NULL").await;
    test.send().await;
    assert_eq!(test.overall().1, "Waiting for a free pod");
}

#[sqlx::test(migrations = false)]
async fn a_deleted_build_leaves_nothing_behind(pool: PgPool) {
    let mut test = Test::new(pool).await;
    test.build(None, "queued").await;
    test.send().await;
    let count =
        "SELECT (SELECT count(*) FROM status_updates) + (SELECT count(*) FROM sent_statuses)";
    for (sql, expected) in [("SELECT 1", 2_i64), ("DELETE FROM builds", 0)] {
        test.run(sql).await;
        test.sender.database.delete_old_statuses().await.unwrap();
        let left: i64 = query_scalar(count).fetch_one(&test.pool).await.unwrap();
        assert_eq!(left, expected);
    }
}
