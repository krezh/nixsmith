use nixsmith_store::Database;
use sqlx::{ConnectOptions, PgPool, query_scalar};

#[sqlx::test(migrations = false)]
async fn several_servers_can_start_on_an_empty_database(pool: PgPool) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let (first, second, third) = tokio::join!(
        Database::connect(&url),
        Database::connect(&url),
        Database::connect(&url),
    );
    for database in [first, second, third] {
        let builds: i64 = query_scalar("SELECT count(*) FROM builds")
            .fetch_one(database.unwrap().pool())
            .await
            .unwrap();
        assert_eq!(builds, 0);
    }
}
