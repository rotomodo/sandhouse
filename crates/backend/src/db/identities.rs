//! What we keep about a linked sign-in (`user_identities`) beyond the link
//! itself: Apple's refresh tokens, for revoking when the account is deleted.
//! Linking is `users::find_or_create_from_identity`.

use sqlx::{PgPool, types::Uuid};

/// A kept refresh token and the client id it was issued to, which revoking
/// it must name. `client` is `None` for tokens kept before that was
/// recorded, all the App ID's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshToken {
    pub token: String,
    pub client: Option<String>,
}

/// Keeps `token`, issued to `client`, for the identity, replacing the one
/// from its last sign-in.
pub async fn set_refresh_token(
    db: &PgPool,
    provider: &str,
    subject: &str,
    token: &str,
    client: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE user_identities SET refresh_token = $3, refresh_token_client = $4
         WHERE provider = $1 AND subject = $2",
        provider,
        subject,
        token,
        client,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The refresh tokens kept for the user's `provider` identities.
pub async fn refresh_tokens(db: &PgPool, user_id: Uuid, provider: &str) -> sqlx::Result<Vec<RefreshToken>> {
    sqlx::query_as!(
        RefreshToken,
        r#"SELECT refresh_token AS "token!", refresh_token_client AS client FROM user_identities
           WHERE user_id = $1 AND provider = $2 AND refresh_token IS NOT NULL"#,
        user_id,
        provider,
    )
    .fetch_all(db)
    .await
}
