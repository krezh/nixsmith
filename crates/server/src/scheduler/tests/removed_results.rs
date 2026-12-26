use nixsmith_store::WantedBuild;
use sqlx::{PgPool, query, query_as, query_scalar};

use super::support::World;

/// What clean-up does with a result that is too old.
async fn remove(world: &World, name: &str) {
    for sql in [
        "DELETE FROM path_info WHERE path::text LIKE '%-' || $1",
        "DELETE FROM objects WHERE $1 <> '' AND id NOT IN (SELECT object_id FROM cache_paths)",
    ] {
        query(sql).bind(name).execute(&world.pool).await.unwrap();
    }
}

async fn start_by_hand(world: &World, build: i64) {
    let (repo, commit): (i64, String) =
        query_as("SELECT repo_id, commit_id FROM builds WHERE id = $1")
            .bind(build)
            .fetch_one(&world.pool)
            .await
            .unwrap();
    let wanted = WantedBuild {
        repo,
        commit: &commit,
        message: None,
        branch: None,
        started_by: "Alex",
    };
    let started = world.database.start_build(&wanted).await.unwrap();
    assert_eq!(started, Some(build));
}

#[sqlx::test(migrations = false)]
async fn starting_a_successful_build_builds_what_is_gone(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:", "b:"]).await;
    let build = world.build("app", "a b").await;
    world.check().await;
    world.succeed("a b").await;
    let done = ["succeeded", "a succeeded", "b succeeded"];
    assert_eq!(world.results(build).await, done);

    // Everything is still there, so no pod starts.
    start_by_hand(&world, build).await;
    world.check().await;
    assert_eq!(world.works().await, [""; 0]);
    assert_eq!(world.results(build).await, done);
    // It says all the same that this build built them.
    let in_cache: i64 = query_scalar("SELECT count(*) FROM outputs WHERE was_in_cache")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert_eq!(in_cache, 0);

    remove(&world, "a").await;
    start_by_hand(&world, build).await;
    world.check().await;
    assert_eq!(world.works().await, ["a"]);
    let expected = ["building", "a waiting", "b succeeded"];
    assert_eq!(world.results(build).await, expected);
    world.succeed("a").await;
    assert_eq!(world.results(build).await, done);
}

#[sqlx::test(migrations = false)]
async fn a_retry_also_builds_what_succeeded_and_is_gone(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:", "b:", "c:"]).await;
    let build = world.build("app", "a b c").await;
    world.check().await;
    world.succeed("a b").await;
    world.fail("c").await;
    world.check().await;
    assert_eq!(world.results(build).await[0], "failed");
    remove(&world, "a").await;
    assert!(world.database.retry_build(build, "Alex").await.unwrap());
    world.check().await;
    assert_eq!(world.works().await, ["a", "c"]);
}
