//! Uploaded files' bytes kept in Postgres (`stored_objects`): on a server
//! without R2, or, with it, until the background job moves them there.
//! And the queue of objects in R2 whose rows are gone
//! (`stored_files_gone`). See `crate::files`.

use sqlx::PgPool;

/// Keeps `data` under `key`. Keys are never written twice, but a retry may
/// write one again: the same bytes, so the first stays.
pub async fn put(db: &PgPool, key: &str, content_type: &str, data: &[u8]) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO stored_objects (key, content_type, data) VALUES ($1, $2, $3) ON CONFLICT (key) DO NOTHING",
        key,
        content_type,
        data,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The bytes kept under `key`, if they're here.
pub async fn get(db: &PgPool, key: &str) -> sqlx::Result<Option<Vec<u8>>> {
    sqlx::query_scalar!("SELECT data FROM stored_objects WHERE key = $1", key).fetch_optional(db).await
}

/// Deletes `key`, if it's here.
pub async fn delete(db: &PgPool, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM stored_objects WHERE key = $1", key).execute(db).await?;
    Ok(())
}

/// Whether anything is kept here.
pub async fn any(db: &PgPool) -> sqlx::Result<bool> {
    sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM stored_objects) AS "any!""#).fetch_one(db).await
}

/// One object to move to R2, oldest first.
pub struct Moving {
    pub key: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// Takes the oldest object kept here but those in `skip`, locked until `tx`
/// ends, skipping any another mover holds. Deleting it (`moved`) in the
/// same transaction once it's in R2 means a row deleted meanwhile waits
/// for that, finds the object gone from here, and queues its key to be
/// deleted from R2 instead (see the `stored_object_gone` trigger).
pub async fn next_to_move(tx: &mut sqlx::PgConnection, skip: &[String]) -> sqlx::Result<Option<Moving>> {
    sqlx::query_as!(
        Moving,
        "SELECT key, content_type, data FROM stored_objects WHERE key <> ALL($1)
         ORDER BY created_at LIMIT 1 FOR UPDATE SKIP LOCKED",
        skip,
    )
    .fetch_optional(&mut *tx)
    .await
}

/// `key` is in R2 now: off the table.
pub async fn moved(tx: &mut sqlx::PgConnection, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM stored_objects WHERE key = $1", key).execute(&mut *tx).await?;
    Ok(())
}

/// Up to `limit` objects whose rows are gone, oldest first.
pub async fn gone(db: &PgPool, limit: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!("SELECT object_key FROM stored_files_gone ORDER BY gone_at LIMIT $1", limit).fetch_all(db).await
}

/// An object whose row is gone, and whether something that can come back
/// (a LaTeX file, a snapshot) still points at it (`object_in_use`).
pub struct Gone {
    pub key: String,
    pub in_use: bool,
}

/// Up to `limit` objects queued as gone at least `grace_secs` ago, oldest
/// first, to delete (or, if they're still in use, to take off the queue).
/// The wait lets a snapshot being written meanwhile note what it needs.
pub async fn gone_due(db: &PgPool, limit: i64, grace_secs: f64) -> sqlx::Result<Vec<Gone>> {
    sqlx::query_as!(
        Gone,
        r#"SELECT object_key AS key, object_in_use(object_key) AS "in_use!"
           FROM stored_files_gone WHERE gone_at <= now() - make_interval(secs => $2)
           ORDER BY gone_at LIMIT $1"#,
        limit,
        grace_secs,
    )
    .fetch_all(db)
    .await
}

/// `key` is deleted, or still in use: off the list.
pub async fn gone_done(db: &PgPool, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM stored_files_gone WHERE object_key = $1", key).execute(db).await?;
    Ok(())
}
