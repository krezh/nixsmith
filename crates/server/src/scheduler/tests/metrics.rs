use nixsmith_core::BuilderEvent;
use sqlx::{PgPool, query};

use super::support::World;
use crate::metrics::collect;

impl World {
    /// The metrics whose names start with this, without the prefix that all of them have.
    async fn metrics(&self, start: &str) -> Vec<String> {
        let text = collect(&self.database, 100, true).await.unwrap();
        let lines = text
            .lines()
            .filter_map(|line| line.strip_prefix("nixsmith_"));
        let found = lines.filter(|line| line.starts_with(start));
        found.map(Into::into).collect()
    }
}

#[sqlx::test(migrations = false)]
async fn metrics_count_what_waits_and_runs(pool: PgPool) {
    let mut world = World::new(pool).await;
    world.derivations(&["a:", "b:", "c: a b"]).await;
    world.max_pods = 1;
    world.build("app", "a").await;
    world.build("other", "b").await;
    world.check().await;
    let builds = [
        r#"builds{state="building"} 2"#,
        r#"builds{state="evaluating"} 0"#,
        r#"builds{state="queued"} 0"#,
    ];
    assert_eq!(world.metrics("builds{").await, builds);
    let steps = [
        r#"steps{state="ready"} 1"#,
        r#"steps{state="running"} 1"#,
        r#"steps{state="waiting"} 0"#,
    ];
    assert_eq!(world.metrics("steps{").await, steps);
    let pods = [r#"pods{kind="build"} 1"#, r#"pods{kind="evaluation"} 0"#];
    assert_eq!(world.metrics("pods{").await, pods);

    world.succeed("a").await;
    assert_eq!(
        world.metrics("cache").await,
        [r#"cache_size_bytes{cache="main"} 1"#]
    );
}

/// Otherwise the numbers would go down, which Prometheus takes for a restart.
#[sqlx::test(migrations = false)]
async fn metrics_still_count_deleted_builds(pool: PgPool) {
    let world = World::new(pool).await;
    world.derivations(&["a:", "b:"]).await;
    let slow = world.build("app", "a").await;
    query("UPDATE builds SET created_at = now() - interval '100 seconds' WHERE id = $1")
        .bind(slow)
        .execute(&world.pool)
        .await
        .unwrap();
    world.check().await;
    world.set_phase(&world.builder_of("a").await, None);
    world.check().await;
    world.check().await;
    let first = world.builder_of("a").await;
    world.succeed("a").await;
    world.report(&first, BuilderEvent::Finished).await.unwrap();
    world.build("app", "b").await;
    world.check().await;
    let second = world.builder_of("b").await;
    world.succeed("b").await;
    world.report(&second, BuilderEvent::Finished).await.unwrap();

    query("DELETE FROM builds")
        .execute(&world.pool)
        .await
        .unwrap();
    query("DELETE FROM steps")
        .execute(&world.pool)
        .await
        .unwrap();
    let ended = [
        r#"ended_pods_total{kind="build",state="finished"} 2"#,
        r#"ended_pods_total{kind="build",state="lost"} 1"#,
    ];
    assert_eq!(world.metrics("ended_pods").await, ended);
    let times = world.metrics("build_duration").await;
    let labels = r#"repo="app",state="succeeded""#;
    for (up_to, builds) in [("30", 1), ("60", 1), ("120", 2), ("28800", 2), ("+Inf", 2)] {
        let line = format!(r#"build_duration_seconds_bucket{{{labels},le="{up_to}"}} {builds}"#);
        assert!(times.contains(&line), "{line} is not in {times:#?}");
    }
    assert!(times.contains(&format!("build_duration_seconds_count{{{labels}}} 2")));
    let sum = format!("build_duration_seconds_sum{{{labels}}} ");
    let sum = times
        .iter()
        .find_map(|line| line.strip_prefix(&sum))
        .unwrap();
    let sum: f64 = sum.parse().unwrap();
    assert!((100.0..130.0).contains(&sum), "{sum}");
}

#[sqlx::test(migrations = false)]
async fn bounds_that_no_build_was_fast_enough_for_count_zero(pool: PgPool) {
    let world = World::new(pool).await;
    let build = world.queued_build("app").await;
    query("UPDATE builds SET created_at = now() - interval '100 seconds' WHERE id = $1")
        .bind(build)
        .execute(&world.pool)
        .await
        .unwrap();
    query("UPDATE builds SET state = 'failed', finished_at = now() WHERE id = $1")
        .bind(build)
        .execute(&world.pool)
        .await
        .unwrap();
    let times = world.metrics("build_duration").await;
    for (up_to, builds) in [("30", 0), ("60", 0), ("120", 1), ("+Inf", 1)] {
        let end = format!(r#"le="{up_to}"}} {builds}"#);
        let found = times.iter().any(|line| line.ends_with(&end));
        assert!(found, "{end} is not in {times:#?}");
    }
}

#[sqlx::test(migrations = false)]
async fn a_retried_build_counts_from_the_retry(pool: PgPool) {
    let world = World::new(pool).await;
    let build = world.queued_build("app").await;
    let ends = "UPDATE builds SET state = 'failed', finished_at = now() WHERE id = $1";
    query(
        "UPDATE builds SET created_at = now() - interval '2 days',
             retried_at = now() - interval '10 seconds' WHERE id = $1",
    )
    .bind(build)
    .execute(&world.pool)
    .await
    .unwrap();
    query(ends).bind(build).execute(&world.pool).await.unwrap();
    let times = world.metrics("build_duration").await;
    assert!(times[0].ends_with(r#"le="30"} 1"#), "{times:#?}");
}
