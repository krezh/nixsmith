use nixsmith_core::views::Warning;
use sqlx::{PgConnection, PgPool, query, query_as};

pub async fn warnings(pool: &PgPool, build: i64) -> Result<Vec<Warning>, sqlx::Error> {
    let rows: Vec<(String, i64)> =
        query_as("SELECT text, times FROM build_warnings WHERE build_id = $1 ORDER BY position")
            .bind(build)
            .fetch_all(pool)
            .await?;
    let warnings = rows.into_iter().map(|(text, times)| Warning {
        text,
        times: times.unsigned_abs(),
    });
    Ok(warnings.collect())
}

pub async fn save_warnings(
    connection: &mut PgConnection,
    build: i64,
    warnings: &[Warning],
) -> Result<(), sqlx::Error> {
    let texts: Vec<&str> = warnings.iter().map(|w| w.text.as_str()).collect();
    let times = warnings.iter().map(|w| i64::try_from(w.times));
    let times: Vec<i64> = times.map(|times| times.unwrap_or(i64::MAX)).collect();
    query(
        "INSERT INTO build_warnings (build_id, position, text, times)
         SELECT $1, position, text, times
         FROM unnest($2::text[], $3::bigint[]) WITH ORDINALITY AS new (text, times, position)",
    )
    .bind(build)
    .bind(texts)
    .bind(times)
    .execute(connection)
    .await?;
    Ok(())
}

/// Before the flake is evaluated again.
pub async fn forget_warnings(connection: &mut PgConnection, build: i64) -> Result<(), sqlx::Error> {
    query("DELETE FROM build_warnings WHERE build_id = $1")
        .bind(build)
        .execute(connection)
        .await?;
    Ok(())
}
