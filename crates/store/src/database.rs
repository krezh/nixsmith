use sqlx::migrate::Migrator;
use sqlx::postgres::PgConnectOptions;
use sqlx::{PgPool, query, query_scalar};

use crate::postgres_version::{UnsupportedPostgres, check_version};

/// Every schema change, oldest first.
pub static MIGRATIONS: Migrator = sqlx::migrate!();

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    UnsupportedPostgres(#[from] UnsupportedPostgres),
    #[error("could not connect to PostgreSQL")]
    Connection(#[from] sqlx::Error),
    #[error("could not update the database schema")]
    Migration(#[from] sqlx::migrate::MigrateError),
}

/// Connection to Nixsmith's PostgreSQL database.
#[derive(Clone, Debug)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    /// Connects and brings the schema up to date.
    pub async fn connect(url: &str) -> Result<Self, ConnectError> {
        let database = Self::open(url).await?;
        database.migrate().await?;
        Ok(database)
    }

    /// Connects without any change to the database, which may have no schema yet.
    pub async fn open(url: &str) -> Result<Self, ConnectError> {
        // PgBouncer refuses settings that it does not know.
        let options = url.parse::<PgConnectOptions>()?.extra_float_digits(None);
        let pool = PgPool::connect_with(options).await?;
        let version = query_scalar("SELECT current_setting('server_version_num')::integer")
            .fetch_one(&pool)
            .await?;
        check_version(version)?;
        Ok(Self { pool })
    }

    /// Brings the schema up to date. Safe to call from several replicas at once.
    pub async fn migrate(&self) -> Result<(), ConnectError> {
        Ok(MIGRATIONS.run(&self.pool).await?)
    }

    /// Whether PostgreSQL answers right now.
    pub async fn answers(&self) -> bool {
        query("SELECT 1").execute(&self.pool).await.is_ok()
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}
