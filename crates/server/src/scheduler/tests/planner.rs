use std::time::Duration;

use nixsmith_store::Change;
use sqlx::{PgPool, query, query_scalar};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::time::timeout;

use super::support::World;

/// Makes a build belong to a pull request, which has a scope of its own.
async fn move_to_pull_request(world: &World, build: i64) {
    query(
        "UPDATE builds SET scope_id = (SELECT id FROM scopes WHERE pull_request IS NOT NULL)
         WHERE id = $1",
    )
    .bind(build)
    .execute(&world.pool)
    .await
    .unwrap();
}

async fn planned(world: &World) -> Vec<i64> {
    query_scalar("SELECT id FROM builds WHERE planned_at IS NOT NULL ORDER BY id")
        .fetch_all(&world.pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn planning_one_build_does_not_hold_up_others(pool: PgPool) {
    let mut world = World::new(pool).await;
    query(
        "INSERT INTO scopes (cache_id, repo_id, pull_request)
         SELECT caches.id, repos.id, 1 FROM caches, repos WHERE resource_name = 'app'",
    )
    .execute(&world.pool)
    .await
    .unwrap();
    world.derivations(&["slow:", "quick:"]).await;
    world.upload("quick").await;
    // An upstream cache that takes every request and never answers.
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    world.set_upstream(&format!("http://{}", upstream.local_addr().unwrap()));
    let slow = world.build("app", "slow").await;

    let (changes, _) = broadcast::channel(16);
    let (settings, saved) = watch::channel(Some(world.resources.clone()));
    let planner = world.planner(saved);
    let running = tokio::spawn(planner.run(changes.subscribe()));
    let (mut request, _) = timeout(Duration::from_secs(20), upstream.accept())
        .await
        .unwrap()
        .unwrap();

    // Both arrive while the first build is planned.
    let mut expected = Vec::new();
    for _ in 0..2 {
        let quick = world.build("app", "quick").await;
        move_to_pull_request(&world, quick).await;
        let mut news = world.database.changes().await.unwrap();
        changes.send(Change::Builds).unwrap();
        expected.push(quick);
        let done = async {
            while planned(&world).await != expected {
                news.next().await.unwrap();
            }
        };
        timeout(Duration::from_secs(20), done).await.unwrap();
    }
    assert!(!expected.contains(&slow));

    // Another replica leads from now on, so the request ends.
    settings.send_replace(None);
    let mut rest = Vec::new();
    let ended = request.read_to_end(&mut rest);
    timeout(Duration::from_secs(20), ended)
        .await
        .unwrap()
        .unwrap();
    assert!(!running.is_finished());
    assert_eq!(planned(&world).await, expected);
    running.abort();
}
