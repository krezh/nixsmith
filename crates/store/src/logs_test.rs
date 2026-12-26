use sqlx::{AssertSqlSafe, ConnectOptions, PgPool};

use super::*;

/// Otherwise reading a long log takes longer with each piece.
#[sqlx::test(migrations = false)]
async fn a_log_is_read_on_without_what_came_before(pool: PgPool) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let _migrated = Database::connect(&url).await.unwrap();
    let mut connection = pool.acquire().await.unwrap();
    // The test has too few rows for an index to pay off.
    query("SET enable_seqscan = off")
        .execute(&mut *connection)
        .await
        .unwrap();
    for derivation in [None, Some(DerivationId(1))] {
        let id = LogId {
            attempt: Uuid::nil(),
            derivation,
        };
        let explain = format!("EXPLAIN {}", text_from(&id));
        let plan: Vec<String> = query_scalar(AssertSqlSafe(explain))
            .bind(id.attempt)
            .bind(derivation.map(|id| id.0))
            .bind(1_i64)
            .bind(PARTS)
            .fetch_all(&mut *connection)
            .await
            .unwrap();
        let conditions = plan.iter().filter(|line| line.contains("Index Cond"));
        let (mut found, all) = (0, plan.join("\n"));
        for condition in conditions {
            found += 1;
            for column in ["attempt_id", "derivation_id", "\"position\""] {
                assert!(condition.contains(column), "{all}");
            }
        }
        assert_eq!(found, 2, "{all}");
        assert!(!all.contains("Filter"), "{all}");
    }
}
