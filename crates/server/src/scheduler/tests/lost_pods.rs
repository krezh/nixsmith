use std::time::Duration;

use nixsmith_core::{BuilderEvent, EventBatch};
use nixsmith_k8s::PodPhase;
use sqlx::{PgPool, query};

use super::support::{World, started, succeeded};

/// `World::check` always starts a new scheduler, so only what happens to pods matters here.
#[sqlx::test(migrations = false)]
async fn a_restart_changes_nothing_for_running_pods(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["lib:", "a: lib"]).await;
    let build = world.build("app", "a").await;
    world.check().await;
    let before = world.builder_of("a").await;
    world.succeed("lib").await;
    for _ in 0..3 {
        world.check().await;
    }
    assert_eq!(world.builder_of("a").await.attempt, before.attempt);
    world.succeed("a").await;
    world.report(&before, BuilderEvent::Finished).await.unwrap();
    world.check().await;
    assert_eq!(world.results(build).await, ["succeeded", "a succeeded"]);
    assert!(world.pods.pods.borrow().is_empty());
}

#[sqlx::test(migrations = false)]
async fn a_deleted_pod_is_replaced_and_repeats_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["one:", "two: one", "three: two", "a: three"])
        .await;
    let build = world.build("app", "a").await;
    world.check().await;
    let lost = world.builder_of("a").await;
    world.succeed("one").await;
    // This one was uploaded, but the pod was gone before it could say so.
    world.report(&lost, started("two")).await.unwrap();
    world.upload("two").await;
    world.report(&lost, started("three")).await.unwrap();
    world.set_phase(&lost, None);
    world.check().await;

    let replacement = world.builder_of("a").await;
    assert_ne!(replacement.attempt, lost.attempt);
    assert_eq!(replacement.work, "a three");
    // The old pod's token does not work any more, should it still be running somewhere.
    world.report(&lost, succeeded("three")).await.unwrap();
    assert_eq!(world.builder_of("a").await.work, "a three");

    world.succeed("three a").await;
    assert_eq!(world.results(build).await, ["succeeded", "a succeeded"]);
}

#[sqlx::test(migrations = false)]
async fn a_silent_pod_is_stopped_and_replaced(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    world.build("app", "a").await;
    world.check().await;
    let silent = world.builder_of("a").await;
    query("UPDATE attempts SET created_at = now() - interval '3 minutes'")
        .execute(&world.pool)
        .await
        .unwrap();
    let alive = EventBatch {
        first: 1,
        events: vec![],
    };
    let database = &world.database;
    database
        .record_step(silent.attempt, silent.step, &alive)
        .await
        .unwrap();
    // It has to answer again within two minutes.
    let next = world.check().await.unwrap();
    assert!(next > Duration::from_secs(100) && next < Duration::from_secs(125));
    assert_eq!(world.builder_of("a").await.attempt, silent.attempt);

    query("UPDATE attempts SET heartbeat_at = now() - interval '3 minutes'")
        .execute(&world.pool)
        .await
        .unwrap();
    world.check().await;
    assert_ne!(world.builder_of("a").await.attempt, silent.attempt);
    assert_eq!(world.pods.pods.borrow().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn three_lost_pods_fail_what_is_left(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["lib:", "a: lib", "b: lib"]).await;
    let build = world.build("app", "a b").await;
    for _ in 0..3 {
        world.check().await;
        world.set_phase(&world.builder_of("lib").await, Some(PodPhase::Ended));
    }
    world.check().await;
    assert!(world.works().await.is_empty());
    let expected = [
        "failed",
        "a dependency_failed lib failed",
        "b dependency_failed lib failed",
    ];
    assert_eq!(world.results(build).await, expected);
}

#[sqlx::test(migrations = false)]
async fn a_pod_that_never_starts_gives_its_place_back(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.max_pods = 1;
    world.derivations(&["a:", "b:"]).await;
    let stuck = world.build("app", "a").await;
    world.build("other", "b").await;
    for _ in 0..3 {
        world.check().await;
        let builder = world.builder_of("a").await;
        world.set_phase(&builder, Some(PodPhase::Waiting));
        // It gets a quarter of an hour, and is looked at again right after that.
        let next = world.check().await.unwrap();
        assert!(next > Duration::from_secs(890) && next < Duration::from_secs(905));
        assert_eq!(world.builder_of("a").await.attempt, builder.attempt);
        query("UPDATE attempts SET created_at = now() - interval '16 minutes'")
            .execute(&world.pool)
            .await
            .unwrap();
    }
    world.check().await;
    assert_eq!(world.works().await, ["b"]);
    let results = world.results(stuck).await;
    assert_eq!(results[0], "failed");
    assert!(results[1].contains("did not start"), "{results:?}");
    assert!(results[1].contains("no node has room"), "{results:?}");
}

#[sqlx::test(migrations = false)]
async fn a_pod_that_cannot_start_is_tried_again(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    let build = world.build("app", "a").await;
    world.pods.refuses.set(true);
    world.check().await;
    assert!(world.works().await.is_empty());
    world.pods.refuses.set(false);
    world.check().await;
    world.succeed("a").await;
    assert_eq!(world.results(build).await, ["succeeded", "a succeeded"]);
}
