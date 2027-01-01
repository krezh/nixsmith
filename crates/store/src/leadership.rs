use std::time::Duration;

use sqlx::postgres::{PgListener, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, query, query_scalar};

use crate::Database;

/// Key of the advisory lock, the same in every replica.
const LOCK: i64 = 0x6e69_7873_6d69_7468;

/// Held by the one replica that runs the controllers. PostgreSQL releases it when the
/// connection closes, so also when the replica crashes.
#[derive(Debug)]
pub struct Leadership {
    /// Has only this connection, so that the lock never ends up in another one's hands.
    pool: PgPool,
    /// The only kind of connection that notices by itself when it is closed.
    connection: PgListener,
}

impl Leadership {
    /// Fails if the connection, and with it the leadership, is gone.
    pub async fn check(&mut self) -> Result<(), sqlx::Error> {
        query("SELECT 1").execute(&mut self.connection).await?;
        Ok(())
    }

    /// Waits until the connection, and with it the leadership, is gone.
    pub async fn lost(&mut self) {
        while let Ok(Some(_)) = self.connection.try_recv().await {}
    }

    pub async fn release(self) {
        drop(self.connection);
        self.pool.close().await;
    }
}

impl Database {
    /// Waits as long as another replica leads, and gets the lock as soon as it is free.
    ///
    /// No statement takes longer than `longest_wait`. PostgreSQL cannot clean up any row that was
    /// replaced since the oldest one started.
    pub async fn lead(&self, longest_wait: Duration) -> Result<Leadership, sqlx::Error> {
        let options = PgPoolOptions::new()
            .max_connections(1)
            .max_lifetime(None)
            .idle_timeout(None);
        let settings = self.pool().connect_options().as_ref().clone();
        // Otherwise it warns about every wait, because that is a slow statement.
        let settings = settings.disable_statement_logging();
        let pool = options.connect_with(settings).await?;
        let mut connection = PgListener::connect_with(&pool).await?;
        connection.eager_reconnect(false);
        query("SELECT set_config('lock_timeout', $1, false)")
            .bind(format!("{}ms", longest_wait.as_millis()))
            .execute(&mut connection)
            .await?;
        // In a block that catches the timeout, since PostgreSQL would log it as an error.
        let wait = format!(
            "DO $$ BEGIN PERFORM pg_advisory_lock({LOCK});
             EXCEPTION WHEN lock_not_available THEN NULL; END $$"
        );
        loop {
            query(AssertSqlSafe(wait.clone()))
                .execute(&mut connection)
                .await?;
            // Also succeeds if this connection already has the lock.
            let is_held: bool = query_scalar("SELECT pg_try_advisory_lock($1)")
                .bind(LOCK)
                .fetch_one(&mut connection)
                .await?;
            if is_held {
                return Ok(Leadership { pool, connection });
            }
        }
    }
}
