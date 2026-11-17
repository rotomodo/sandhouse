use models::user::User;
use sqlx::{PgExecutor, PgPool, types::Uuid};

/// Stores a new session, and prunes expired ones while we're here.
pub async fn create(db: impl PgExecutor<'_>, token_hash: &[u8], user_id: Uuid, days: i32) -> sqlx::Result<()> {
    // Clears out expired sessions in the same statement.
    sqlx::query!(
        "WITH expired AS (DELETE FROM sessions WHERE expires_at < now())
         INSERT INTO sessions (token_hash, user_id, expires_at)
         VALUES ($1, $2, now() + make_interval(days => $3))",
        token_hash,
        user_id,
        days,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn find_user(db: &PgPool, token_hash: &[u8]) -> sqlx::Result<Option<User>> {
    sqlx::query_as!(
        User,
        "SELECT u.* FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > now() AND u.suspended_at IS NULL",
        token_hash,
    )
    .fetch_optional(db)
    .await
}

pub async fn delete(db: &PgPool, token_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = $1", token_hash).execute(db).await?;
    Ok(())
}

/// Signs the user out everywhere except the session making the request.
pub async fn delete_others(db: &PgPool, user_id: Uuid, keep_token_hash: &[u8]) -> sqlx::Result<u64> {
    let result =
        sqlx::query!("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2", user_id, keep_token_hash,)
            .execute(db)
            .await?;
    Ok(result.rows_affected())
}

/// Whether the session started (that is, its user signed in) within the
/// last `minutes`.
pub async fn is_recent(db: &PgPool, token_hash: &[u8], minutes: i32) -> sqlx::Result<bool> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (
               SELECT 1 FROM sessions
               WHERE token_hash = $1 AND created_at > now() - make_interval(mins => $2)
           ) AS "recent!""#,
        token_hash,
        minutes,
    )
    .fetch_one(db)
    .await?;
    Ok(row.recent)
}
