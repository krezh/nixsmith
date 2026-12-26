use nixsmith_core::BuilderEvent;
use nixsmith_store::RecordEventsError;
use serde_json::json;
use sqlx::{PgPool, query, query_scalar};

use super::support::{World, failed, succeeded};

#[sqlx::test(migrations = false)]
async fn a_build_goes_from_plan_to_success(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["libc:", "lib: libc", "a: lib", "b: lib own", "own:"])
        .await;
    let build = world.build("app", "a b").await;
    world.check().await;
    assert_eq!(world.works().await, ["lib libc"]);

    world.succeed("libc").await;
    world.check().await;
    assert_eq!(world.works().await, ["lib"]);
    // The outputs start as soon as `lib` is there, even though the first pod has not ended.
    let first = world.builder_of("lib").await;
    world.succeed("lib").await;
    world.check().await;
    assert_eq!(world.works().await, ["a", "b own"]);
    world.report(&first, BuilderEvent::Finished).await.unwrap();

    world.succeed("a").await;
    assert_eq!(
        world.results(build).await,
        ["building", "a succeeded", "b waiting"]
    );
    world.succeed("own b").await;
    assert_eq!(
        world.results(build).await,
        ["succeeded", "a succeeded", "b succeeded"]
    );
}

/// Others wait for the lock meanwhile, and each statement goes to the database and back.
#[sqlx::test(migrations = false)]
async fn a_plan_with_many_steps_is_saved_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    sqlx::raw_sql(
        "CREATE TABLE statements (kind text);
         CREATE FUNCTION note() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN INSERT INTO statements VALUES (TG_TABLE_NAME); RETURN NULL; END $$;
         CREATE TRIGGER note AFTER INSERT ON steps EXECUTE FUNCTION note();
         CREATE TRIGGER note AFTER INSERT ON step_derivations EXECUTE FUNCTION note();
         CREATE TRIGGER note AFTER INSERT ON step_inputs EXECUTE FUNCTION note();",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    let graph = ["lib:", "a: lib", "b: lib", "c: lib", "d: lib", "e: lib"];
    world.derivations(&graph).await;
    world.build("app", "a b c d e").await;
    world.check().await;
    let count = async |sql| -> i64 { query_scalar(sql).fetch_one(&world.pool).await.unwrap() };
    assert_eq!(count("SELECT count(*) FROM steps").await, 6);
    assert_eq!(count("SELECT count(*) FROM step_inputs").await, 5);
    assert_eq!(count("SELECT count(*) FROM statements").await, 3);
}

#[sqlx::test(migrations = false)]
async fn what_a_cache_has_is_not_built(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["lib:", "a: lib", "b: lib"]).await;
    world.upload("lib").await;
    world.upload("a").await;
    let build = world.build("app", "a b").await;
    world.check().await;
    assert_eq!(world.works().await, ["b"]);
    assert_eq!(
        world.results(build).await,
        ["building", "a succeeded", "b waiting"]
    );
    world.check().await;
    let database = &world.database;
    let summary = database.build_summary(build, false).await.unwrap().unwrap();
    let work = database.build_work(build).await.unwrap();
    let details = work.details(summary).unwrap();
    // `lib` and `a`.
    assert_eq!(details.derivations_in_caches, Some(2));
    let [a, b] = &details.outputs[..] else {
        panic!("{details:?}")
    };
    assert_eq!((a.was_in_cache, b.was_in_cache), (true, false));
    assert_eq!((a.progress.total, b.progress.total), (0, 1));
    assert_eq!(b.progress.pods[0].node.as_deref(), Some("node-1"));

    world.upload("b").await;
    let other = world.build("other", "a").await;
    world.check().await;
    assert_eq!(world.results(other).await, ["succeeded", "a succeeded"]);
}

#[sqlx::test(migrations = false)]
async fn builds_share_steps(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["libc:", "lib: libc", "a: lib", "b: lib"])
        .await;
    let first = world.build("app", "a b").await;
    let second = world.build("other", "b").await;
    world.check().await;
    assert_eq!(world.works().await, ["lib libc"]);
    world.succeed("libc lib").await;
    world.check().await;
    world.succeed("a b").await;
    assert_eq!(
        world.results(first).await,
        ["succeeded", "a succeeded", "b succeeded"]
    );
    assert_eq!(world.results(second).await, ["succeeded", "b succeeded"]);
}

#[sqlx::test(migrations = false)]
async fn a_build_knows_only_its_own_part_of_a_shared_step(pool: PgPool) {
    let world = World::new(pool).await;
    world
        .derivations(&["base:", "lib: base", "secret:", "a: lib secret", "b: lib"])
        .await;
    world.build("app", "a").await;
    world.check().await;
    assert_eq!(world.works().await, ["a base lib secret"]);
    let other = world.build("other", "b").await;
    world.check().await;
    let work = world.database.build_work(other).await.unwrap();
    let derivations = work.derivations(None).unwrap().unwrap();
    let names: Vec<String> = derivations.into_iter().map(|d| d.name).collect();
    assert_eq!(names, ["base", "lib", "b"]);
    let database = &world.database;
    let summary = database.build_summary(other, false).await.unwrap().unwrap();
    let details = work.details(summary).unwrap();
    assert_eq!(details.derivations_in_caches, Some(0));
}

#[sqlx::test(migrations = false)]
async fn a_big_derivation_gets_its_own_pod(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.set_policy(json!({"bigDerivations": ["linux"]}));
    let graph = [
        "config:",
        "linux-6.18: config",
        "lib:",
        "a: linux-6.18 lib",
        "b: linux-6.18 lib",
    ];
    world.derivations(&graph).await;
    world.build("app", "a b").await;
    world.check().await;
    assert_eq!(world.works().await, ["config lib"]);
    world.succeed("config lib").await;
    world.check().await;
    assert_eq!(world.works().await, ["linux-6.18"]);
}

#[sqlx::test(migrations = false)]
async fn an_output_whose_dependency_no_pod_can_build_is_skipped(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["arm:", "a: arm", "b:"]).await;
    query("UPDATE derivations SET system = 'aarch64-linux' WHERE name = 'arm'")
        .execute(&world.pool)
        .await
        .unwrap();
    let build = world.build("app", "a b").await;
    world.check().await;
    assert_eq!(world.works().await, ["b"]);
    let expected = [
        "building",
        "a skipped arm: no builder for aarch64-linux",
        "b waiting",
    ];
    assert_eq!(world.results(build).await, expected);
}

#[sqlx::test(migrations = false)]
async fn a_missing_recipe_means_evaluating_again(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:"]).await;
    query("UPDATE scope_derivations SET bundle_id = NULL")
        .execute(&world.pool)
        .await
        .unwrap();
    let build = world.build("app", "a").await;
    world.check().await;
    assert_eq!(world.results(build).await[0], "evaluating");
    let evaluations: i64 =
        query_scalar("SELECT count(*) FROM attempts WHERE evaluated_build_id = $1")
            .bind(build)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert_eq!(evaluations, 1);
}

#[sqlx::test(migrations = false)]
async fn a_builder_cannot_claim_what_is_not_true(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:", "b:"]).await;
    let build = world.build("app", "a").await;
    world.check().await;
    let builder = world.builder_of("a").await;
    let refused = world.report(&builder, succeeded("a")).await;
    assert!(matches!(refused, Err(RecordEventsError::MissingOutputs(_))));
    let refused = world.report(&builder, failed("b")).await;
    assert!(matches!(refused, Err(RecordEventsError::NotInStep(_))));
    let refused = world.report(&builder, BuilderEvent::Finished).await;
    assert!(matches!(refused, Err(RecordEventsError::Unfinished)));
    assert_eq!(world.results(build).await, ["building", "a waiting"]);
}

/// They come in a random order, so with many libraries some come after `app`.
#[sqlx::test(migrations = false)]
async fn different_outputs_of_the_same_derivation_are_looked_up(pool: PgPool) {
    let world = World::new(pool).await;
    let libraries: Vec<String> = (0..100).map(|number| format!("lib{number}")).collect();
    let all = libraries.join(" ");
    let mut graph: Vec<String> = libraries.iter().map(|name| format!("{name}:")).collect();
    graph.extend([format!("app: {all}"), format!("root: app {all}")]);
    let graph: Vec<&str> = graph.iter().map(String::as_str).collect();
    world.derivations(&graph).await;
    query(
        "INSERT INTO derivation_outputs (derivation_id, name, path)
         SELECT id, 'dev', replace(path::text, '.drv', '-dev') FROM derivations
         WHERE name LIKE 'lib%'",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    query(
        "UPDATE derivation_inputs SET outputs = '{dev}' FROM derivations
         WHERE id = derivation_id AND name = 'app'",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    for library in &libraries {
        world.upload(library).await;
        world.upload(&format!("{library}-dev")).await;
    }
    world.build("app", "root").await;
    world.check().await;
    assert_eq!(world.works().await, ["app root"]);
}
