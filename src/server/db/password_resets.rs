use crate::models::user::User;
use sqlx::{PgPool, types::Uuid};

/// Any account with this email, matched case-insensitively like the unique
/// index; Google-only accounts too, since a reset can give them a password.
pub async fn find_user_by_email(db: &PgPool, email: &str) -> sqlx::Result<Option<User>> {
    sqlx::query_as!(User, "SELECT * FROM users WHERE lower(email) = lower($1)", email)
        .fetch_optional(db)
        .await
}

/// Stores a fresh link for `email`, replacing the user's previous one.
pub async fn create(db: &PgPool, user_id: Uuid, email: &str, token_hash: &[u8], minutes: i32) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO password_resets (token_hash, user_id, email, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(mins => $4))
         ON CONFLICT (user_id) DO UPDATE
         SET token_hash = EXCLUDED.token_hash, email = EXCLUDED.email,
             created_at = now(), expires_at = EXCLUDED.expires_at",
        token_hash,
        user_id,
        email,
        minutes,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Uses up a link and sets the password to `hash`. Opening the link proved
/// the owner reads that inbox, so the email counts as verified too, and every
/// session ends: whoever else was signed in is signed out. Returns the user,
/// or `None` (changing nothing else) when the link is unknown, used, expired
/// or went to an address the account no longer has. Any of those still uses
/// it up.
pub async fn consume(db: &PgPool, token_hash: &[u8], hash: &str) -> sqlx::Result<Option<User>> {
    let mut tx = db.begin().await?;

    let link = sqlx::query!(
        r#"DELETE FROM password_resets WHERE token_hash = $1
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
    let Some(user) = user else {
        tx.commit().await?;
        return Ok(None);
    };

    sqlx::query!(
        "INSERT INTO user_passwords (user_id, hash) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET hash = EXCLUDED.hash",
        user.id,
        hash,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM sessions WHERE user_id = $1", user.id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(Some(user))
}

/// Whether the user was sent a link within the last `seconds`, so the form
/// can't flood an inbox.
pub async fn sent_within(db: &PgPool, user_id: Uuid, seconds: f64) -> sqlx::Result<bool> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (
               SELECT 1 FROM password_resets
               WHERE user_id = $1 AND created_at > now() - make_interval(secs => $2)
           ) AS "recent!""#,
        user_id,
        seconds,
    )
    .fetch_one(db)
    .await?;
    Ok(row.recent)
}
