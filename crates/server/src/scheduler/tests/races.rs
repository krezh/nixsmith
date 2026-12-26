//! What arrives at the server while the scheduler decides something else.

use nixsmith_core::{EventBatch, WorkerEvent};
use nixsmith_store::Work;
use sqlx::{PgPool, query, query_scalar};

use super::support::World;

#[sqlx::test(migrations = false)]
async fn a_build_whose_branch_comes_back_is_not_cancelled(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    let build = world.build("app", "a").await;
    let point = |is_current: bool| {
        query("UPDATE build_refs SET is_current = $1")
            .bind(is_current)
            .execute(&world.pool)
    };
    query(
        "INSERT INTO build_refs (build_id, repo_id, kind, name)
         SELECT id, repo_id, 'branch', 'main' FROM builds",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    point(false).await.unwrap();

    let database = &world.database;
    let superseded = database.superseded_builds().await.unwrap()[0];
    point(true).await.unwrap();
    let cancelled = database.cancel_superseded(superseded, "replaced");
    assert!(!cancelled.await.unwrap());
    assert_eq!(world.results(build).await, ["building", "a waiting"]);

    point(false).await.unwrap();
    let cancelled = database.cancel_superseded(superseded, "replaced");
    assert!(cancelled.await.unwrap());
    assert_eq!(world.results(build).await, ["cancelled", "a cancelled"]);
}

#[sqlx::test(migrations = false)]
async fn an_evaluation_that_just_finished_is_not_given_up(pool: PgPool) {
    let world = World::new(pool).await;
    let database = &world.database;
    let state = async |build: i64| -> String {
        query_scalar("SELECT state FROM builds WHERE id = $1")
            .bind(build)
            .fetch_one(&world.pool)
            .await
            .unwrap()
    };
    for (finishes, expected) in [(true, "building"), (false, "failed")] {
        let build = world.queued_build("app").await;
        let started = database.start_attempt(Work::Evaluation(build)).await;
        let (attempt, _) = started.unwrap().unwrap();
        if finishes {
            // After the scheduler saw that the pod is gone.
            let batch = EventBatch {
                first: 1,
                events: vec![WorkerEvent::Finished { error: None }],
            };
            let recorded = database.record_evaluation(attempt, build, &[], &batch);
            recorded.await.unwrap();
        }
        let failed = database.fail_evaluation(attempt, build, "the pod is gone");
        assert_eq!(failed.await.unwrap(), !finishes);
        assert_eq!(state(build).await, expected);
    }
}
