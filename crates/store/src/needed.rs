use sqlx::{PgConnection, query};

/// Notes that these paths are used, so that clean-up leaves them alone for at least a day.
///
/// Look for the paths after this, in a statement of its own. If clean-up was just removing one,
/// this waits for it, and only then it is certain which ones are left.
///
/// Once an hour is enough, so most uses cost no write.
pub(crate) async fn mark_needed(
    connection: &mut PgConnection,
    scopes: &[i64],
    paths: &[&str],
) -> Result<(), sqlx::Error> {
    // Locked in a fixed order, so that two of these cannot block each other.
    query(
        "WITH used AS (
             SELECT id FROM objects
             WHERE last_needed_at < now() - interval '1 hour' AND id IN (
                 SELECT object_id FROM cache_paths
                 WHERE scope_id = ANY ($1) AND path = ANY ($2::text[]))
             ORDER BY id FOR UPDATE)
         UPDATE objects SET last_needed_at = now() FROM used WHERE objects.id = used.id",
    )
    .bind(scopes)
    .bind(paths)
    .execute(connection)
    .await?;
    Ok(())
}
