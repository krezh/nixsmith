use sqlx::{PgConnection, query};

/// Key of the advisory lock, the same in every replica.
const LOCK: i64 = 0x6e69_7873_6368_6564;

/// Changes to steps follow one another until the end of the transaction, also between replicas.
/// Has to be taken before any row is locked.
pub(crate) async fn lock_scheduling(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    query("SELECT pg_advisory_xact_lock($1)")
        .bind(LOCK)
        .execute(connection)
        .await?;
    Ok(())
}
