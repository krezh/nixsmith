use nixsmith_core::BuilderEvent;
use nixsmith_store::RunningPods;
use sqlx::{PgPool, query};

use super::support::{World, started};

const REASON: &str = "cancelled by a user";

#[sqlx::test(migrations = false)]
async fn cancelling_stops_pods_that_no_other_build_needs(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["x:", "own:", "a: x", "b: own"]).await;
    let first = world.build("app", "a b").await;
    let second = world.build("other", "a").await;
    let evaluated = world.queued_build("app").await;
    world.check().await;
    assert_eq!(world.works().await, ["a x", "b own"]);
    let running = world.builder_of("own").await;
    world.report(&running, started("own")).await.unwrap();
    for build in [first, evaluated] {
        let database = &world.database;
        database
            .cancel_build(build, REASON, RunningPods::Stop)
            .await
            .unwrap();
    }
    world.check().await;
    assert_eq!(
        world.results(first).await,
        ["cancelled", "a cancelled", "b cancelled"]
    );
    assert_eq!(world.results(evaluated).await, ["cancelled"]);
    assert_eq!(world.pods.pods.borrow().len(), 1);
    world.succeed("x a").await;
    assert_eq!(world.results(second).await, ["succeeded", "a succeeded"]);
    assert_eq!(world.results(first).await[0], "cancelled");
}

#[sqlx::test(migrations = false)]
async fn a_newer_commit_replaces_a_build_but_running_pods_finish(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["x:", "a: x", "b: x"]).await;
    let build = world.build("app", "a b").await;
    query(
        "INSERT INTO build_refs (build_id, repo_id, kind, name)
         SELECT id, repo_id, 'branch', 'main' FROM builds",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    world.check().await;
    assert_eq!(world.results(build).await[0], "building");
    query("UPDATE build_refs SET is_current = false")
        .execute(&world.pool)
        .await
        .unwrap();
    world.check().await;
    let expected = ["cancelled", "a cancelled", "b cancelled"];
    assert_eq!(world.results(build).await, expected);

    let running = world.builder_of("x").await;
    world.succeed("x").await;
    world
        .report(&running, BuilderEvent::Finished)
        .await
        .unwrap();
    world.check().await;
    assert!(world.pods.pods.borrow().is_empty());
}

#[sqlx::test(migrations = false)]
async fn a_retry_builds_only_what_failed(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["bad:", "good:", "a: bad", "b: good", "c: good"])
        .await;
    let build = world.build("app", "a b c").await;
    assert!(!world.database.retry_build(build, "alex").await.unwrap());
    world.check().await;
    world.fail("bad").await;
    world.succeed("good").await;
    world.check().await;
    world.succeed("b c").await;
    assert_eq!(world.results(build).await[0], "failed");

    assert!(world.database.retry_build(build, "alex").await.unwrap());
    world.check().await;
    assert_eq!(world.works().await, ["a bad"]);
    world.succeed("bad a").await;
    let expected = ["succeeded", "a succeeded", "b succeeded", "c succeeded"];
    assert_eq!(world.results(build).await, expected);
}

#[sqlx::test(migrations = false)]
async fn an_interrupted_evaluation_is_repeated(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    let build = world.build("app", "a").await;
    // Its outputs are known, but not everything for building them was uploaded.
    query("UPDATE builds SET state = 'evaluating', evaluated_at = NULL")
        .execute(&world.pool)
        .await
        .unwrap();
    let database = &world.database;
    database
        .cancel_build(build, REASON, RunningPods::Stop)
        .await
        .unwrap();
    assert!(database.retry_build(build, "alex").await.unwrap());
    let waiting = database.waiting_evaluations().await.unwrap();
    assert_eq!(waiting.len(), 1);
    world.check().await;
    assert!(world.works().await.is_empty());
}

#[sqlx::test(migrations = false)]
async fn a_cancelled_build_can_be_retried(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    let build = world.build("app", "a").await;
    world.check().await;
    world
        .database
        .cancel_build(build, REASON, RunningPods::Stop)
        .await
        .unwrap();
    assert!(world.database.retry_build(build, "alex").await.unwrap());
    world.check().await;
    world.succeed("a").await;
    assert_eq!(world.results(build).await, ["succeeded", "a succeeded"]);
}
