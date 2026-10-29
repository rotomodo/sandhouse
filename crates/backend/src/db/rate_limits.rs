//! Hourly caps on how often something can happen, per key: the contact
//! form, new OAuth apps. Counted in postgres (`rate_limit_hits`) so every
//! server shares the count, and a restart doesn't reset it.

use sqlx::PgPool;

/// Counts one more against `bucket` for `key` and says yes, unless `key`
/// already had `max` in the last hour; then nothing is counted.
pub async fn allow(db: &PgPool, bucket: &str, key: &str, max: i64) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    // One request per key at a time, so two at once can't both take the
    // last one. Held until the transaction ends.
    sqlx::query_scalar!(
        r#"SELECT true AS "locked!" FROM pg_advisory_xact_lock(hashtextextended($1 || ':' || $2, 0))"#,
        bucket,
        key,
    )
    .fetch_one(&mut *tx)
    .await?;
    let allowed = sqlx::query_scalar!(
        r#"INSERT INTO rate_limit_hits (bucket, key)
           SELECT $1, $2
           WHERE (SELECT count(*) FROM rate_limit_hits
                  WHERE bucket = $1 AND key = $2 AND at > now() - interval '1 hour') < $3
           RETURNING true AS "allowed!""#,
        bucket,
        key,
        max,
    )
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    tx.commit().await?;
    Ok(allowed)
}

/// Forgets hits more than an hour old, which no cap looks at any more.
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    let done = sqlx::query!("DELETE FROM rate_limit_hits WHERE at <= now() - interval '1 hour'").execute(db).await?;
    Ok(done.rows_affected())
}
