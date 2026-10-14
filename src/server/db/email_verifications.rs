use crate::models::user::User;
use sqlx::{PgPool, types::Uuid};

/// Stores a fresh link for `email`, replacing the user's previous one.
pub async fn create(db: &PgPool, user_id: Uuid, email: &str, token_hash: &[u8], hours: i32) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO email_verifications (token_hash, user_id, email, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(hours => $4))
         ON CONFLICT (user_id) DO UPDATE
         SET token_hash = EXCLUDED.token_hash, email = EXCLUDED.email,
             created_at = now(), expires_at = EXCLUDED.expires_at",
        token_hash,
        user_id,
        email,
        hours,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Uses up a link: marks the user's email verified and returns the user.
/// `None` when the link is unknown, used, expired, or went to an address the
/// account no longer has. Any of those still uses it up.
pub async fn consume(db: &PgPool, token_hash: &[u8]) -> sqlx::Result<Option<User>> {
    let mut tx = db.begin().await?;

    let link = sqlx::query!(
        r#"DELETE FROM email_verifications WHERE token_hash = $1
           RETURNING user_id, email, expires_at > now() AS "live!""#,
        token_hash,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(link) = link.filter(|link| link.live) else {
        tx.commit().await?;
        return Ok(None);
    };

    let user = sqlx::query_as!(
        User,
        "UPDATE users SET email_verified = true
         WHERE id = $1 AND lower(email) = lower($2)
         RETURNING *",
        link.user_id,
        link.email,
    )
    .fetch_optional(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(user)
}

/// Whether the user was sent a link within the last `seconds`, to space out
/// resends.
pub async fn sent_within(db: &PgPool, user_id: Uuid, seconds: f64) -> sqlx::Result<bool> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (
               SELECT 1 FROM email_verifications
               WHERE user_id = $1 AND created_at > now() - make_interval(secs => $2)
           ) AS "recent!""#,
        user_id,
        seconds,
    )
    .fetch_one(db)
    .await?;
    Ok(row.recent)
}
