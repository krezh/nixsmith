use std::sync::Arc;
use std::time::Duration;

use object_store::memory::InMemory;
use sqlx::{ConnectOptions, PgPool, query, query_scalar};
use tokio::time::timeout;

use super::*;

const PAUSE: Duration = Duration::from_millis(20);

/// Ends when a query waits for the lock.
async fn wait_for_blocked(pool: &PgPool) {
    let find = "SELECT EXISTS (SELECT 1 FROM pg_locks JOIN pg_database ON oid = database
                WHERE datname = current_database() AND NOT granted)";
    while !query_scalar::<_, bool>(find).fetch_one(pool).await.unwrap() {
        sleep(PAUSE).await;
    }
}

#[sqlx::test(migrations = false)]
async fn the_check_goes_on_while_nobody_waits_for_it(pool: PgPool) {
    let url = pool.connect_options().to_url_lossy().to_string();
    let database = Database::connect(&url).await.unwrap();
    let storage = ObjectStorage::new(Arc::new(InMemory::new()));
    let mut lock = pool.begin().await.unwrap();
    query("LOCK TABLE chunks")
        .execute(&mut *lock)
        .await
        .unwrap();

    let mut role = Role::new(&database, &storage);
    tokio::select! {
        () = role.changed() => panic!("leads without a check"),
        () = wait_for_blocked(&pool) => {}
    }
    lock.rollback().await.unwrap();

    // The controllers need these connections for what they do in between.
    let connections = database.pool();
    let all_free = async {
        while connections.num_idle() < connections.size() as usize {
            sleep(PAUSE).await;
        }
    };
    timeout(RETRY, all_free)
        .await
        .expect("a connection is kept");
    timeout(RETRY, role.changed()).await.unwrap();
    assert!(role.leads());
}
