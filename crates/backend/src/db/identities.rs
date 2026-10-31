//! What we keep about a linked sign-in (`user_identities`) beyond the link
//! itself: Apple's refresh tokens, for revoking when the account is deleted.
//! Linking is `users::find_or_create_from_identity`.

use sqlx::{PgPool, types::Uuid};

/// Keeps `token` for the identity, replacing the one from its last sign-in.
pub async fn set_refresh_token(db: &PgPool, provider: &str, subject: &str, token: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE user_identities SET refresh_token = $3 WHERE provider = $1 AND subject = $2",
        provider,
        subject,
        token,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The refresh tokens kept for the user's `provider` identities.
pub async fn refresh_tokens(db: &PgPool, user_id: Uuid, provider: &str) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        r#"SELECT refresh_token AS "refresh_token!" FROM user_identities
           WHERE user_id = $1 AND provider = $2 AND refresh_token IS NOT NULL"#,
        user_id,
        provider,
    )
    .fetch_all(db)
    .await
}
