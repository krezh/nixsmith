use nixsmith_k8s::PodPhase;
use serde_json::json;
use sqlx::PgPool;

use super::support::{World, started};

#[sqlx::test(migrations = false)]
async fn a_failure_stops_only_what_needs_it(pool: PgPool) {
    let world = World::new(pool).await;
    let graph = [
        "bad:",
        "middle: bad",
        "good:",
        "a: middle",
        "b: good",
        "c: middle good",
    ];
    world.derivations(&graph).await;
    let build = world.build("app", "a b c").await;
    world.check().await;
    world.fail("bad").await;
    world.check().await;
    world.succeed("good").await;
    world.check().await;
    assert_eq!(world.works().await, ["b"]);
    world.succeed("b").await;
    let expected = [
        "failed",
        "a dependency_failed bad failed",
        "b succeeded",
        "c dependency_failed bad failed",
    ];
    assert_eq!(world.results(build).await, expected);
}

#[sqlx::test(migrations = false)]
async fn a_shared_step_does_not_fail_builds_that_need_another_part(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["x:", "y:", "a: x y", "b: x y", "c: x"])
        .await;
    world.build("app", "a b").await;
    let other = world.build("other", "c").await;
    world.check().await;
    world.fail("y").await;
    world.succeed("x").await;
    world.check().await;
    world.succeed("c").await;
    assert_eq!(world.results(other).await, ["succeeded", "c succeeded"]);
}

#[sqlx::test(migrations = false)]
async fn running_out_of_memory_fails_only_what_was_building(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["huge:", "small:", "a: huge", "b: small", "c: huge small"])
        .await;
    let build = world.build("app", "a b c").await;
    world.check().await;
    let builder = world.builder_of("huge").await;
    world.report(&builder, started("huge")).await.unwrap();
    world.set_phase(&builder, Some(PodPhase::OutOfMemory));
    world.check().await;
    world.succeed("small").await;
    world.check().await;
    world.succeed("b").await;
    let results = world.results(build).await;
    assert_eq!(results[0], "failed");
    assert_eq!(results[1], "a dependency_failed huge failed");
    assert_eq!(results[2], "b succeeded");
}

/// Without this, such a pod would be replaced forever.
#[sqlx::test(migrations = false)]
async fn a_limit_reached_before_any_build_counts_as_lost(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    let build = world.build("app", "a").await;
    for _ in 0..3 {
        world.check().await;
        world.set_phase(&world.builder_of("a").await, Some(PodPhase::OutOfMemory));
    }
    world.check().await;
    let expected = ["failed", "a failed out of memory (3 pods were lost)"];
    assert_eq!(world.results(build).await, expected);
}

#[sqlx::test(migrations = false)]
async fn a_pod_that_ran_out_of_memory_gets_more(pool: PgPool) {
    let mut world = World::new(pool).await;
    let builder = json!({"maxMemory": "10Gi", "resources": {"limits": {"memory": "3Gi"}}});
    world.set_policy(json!({"builder": builder}));
    world.derivations(&["small:", "huge: small"]).await;
    let build = world.build("app", "huge").await;
    world.check().await;
    world.succeed("small").await;
    for _ in 0..3 {
        let builder = world.builder_of("huge").await;
        // What succeeded is not built again.
        assert_eq!(builder.work, "huge");
        world.report(&builder, started("huge")).await.unwrap();
        world.set_phase(&builder, Some(PodPhase::OutOfMemory));
        world.check().await;
    }
    assert_eq!(*world.pods.memory.borrow(), ["3Gi", "6144Mi", "10240Mi"]);
    let expected = [
        "failed",
        "huge failed out of memory with a limit of 10240 MiB",
    ];
    assert_eq!(world.results(build).await, expected);
}
