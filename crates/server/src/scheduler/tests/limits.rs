use nixsmith_k8s::PodPhase;
use serde_json::json;
use sqlx::PgPool;

use super::support::World;

#[sqlx::test(migrations = false)]
async fn a_replacement_gets_no_more_memory_than_allowed(pool: PgPool) {
    let mut world = World::new(pool).await;
    let resources = json!({"limits": {"memory": "2Gi"}});
    world.set_policy(json!({"builder": {"resources": resources, "maxMemory": "8Gi"}}));
    world.derivations(&["a:"]).await;
    world.build("app", "a").await;
    world.check().await;
    let builder = world.builder_of("a").await;
    let database = &world.database;
    let said = database.record_memory(builder.attempt, builder.step, 900 << 30, 1);
    said.await.unwrap();
    world.set_phase(&builder, Some(PodPhase::Ended));
    world.check().await;
    assert_eq!(*world.pods.memory.borrow(), ["2Gi", "8192Mi"]);
}

#[sqlx::test(migrations = false)]
async fn without_its_input_credentials_an_evaluation_takes_no_place(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.max_pods = 1;
    let held = world.queued_build("app").await;
    let other = world.queued_build("other").await;
    world.missing_credentials.0.insert("app".into());
    world.check().await;
    let running = world.database.running_evaluations().await.unwrap();
    let running: Vec<i64> = running.iter().map(|running| running.build).collect();
    assert_eq!(running, [other]);
    assert_eq!(world.results(held).await, ["queued"]);

    world.missing_credentials.0.clear();
    world.max_pods = 2;
    world.check().await;
    assert_eq!(world.results(held).await, ["evaluating"]);
}

/// Kubernetes never answers in these tests.
#[sqlx::test(migrations = false)]
async fn no_evaluation_starts_before_its_input_credentials_are_read(pool: PgPool) {
    let mut world = World::new(pool).await;
    let repository = json!({"apiVersion": "nixsmith.dev/v1alpha1", "kind": "Repository",
        "metadata": {"name": "app"}, "spec": {"gitHostRef": {"name": "git"}, "owner": "owner",
        "name": "app", "cacheRef": {"name": "main"},
        "inputCredentialsSecretRef": {"name": "inputs"}}});
    world.resources.repositories = vec![serde_json::from_value(repository).unwrap()];
    let build = world.queued_build("app").await;
    for _ in 0..4 {
        world.check().await;
    }
    // It was not even counted as lost.
    assert_eq!(world.results(build).await, ["queued"]);
}

#[sqlx::test(migrations = false)]
async fn evaluations_and_steps_count_towards_the_limits(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.max_pods = 3;
    world.set_max_pods_of_app(Some(2));
    world.derivations(&["a:", "b:", "c:", "d:"]).await;
    world.queued_build("app").await;
    world.build("app", "a b").await;
    world.check().await;
    // One evaluation and one step.
    assert_eq!(world.pods.pods.borrow().len(), 2);
    assert_eq!(world.works().await, ["a"]);

    // The other repo starts even though its build is newer, but only up to the total.
    world.build("other", "c d").await;
    world.check().await;
    assert_eq!(world.works().await, ["a", "c"]);
    world.succeed("c").await;
    world.check().await;
    assert_eq!(world.pods.pods.borrow().len(), 3);
}
