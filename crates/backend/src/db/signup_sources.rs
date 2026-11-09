//! Which link brought someone (`signup_sources`): the `?src=` tag they
//! arrived with, noted when they make an account. How it's caught is
//! `signup_source`.

use sqlx::{PgPool, types::Uuid};

/// Notes `source` for `user` if the account is new: made in the last ten
/// minutes, which every browser sign-up is, since it signs in straight after
/// making the account. An older account signing in again gets nothing, so a
/// tag picked up years after joining isn't taken for how they joined. The
/// first one noted stays.
pub async fn record(db: &PgPool, user: Uuid, source: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO signup_sources (user_id, source)
         SELECT id, $2 FROM users
         WHERE id = $1 AND NOT is_guest AND created_at > now() - interval '10 minutes'
         ON CONFLICT (user_id) DO NOTHING",
        user,
        source,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The tag `user` signed up with, if any.
pub async fn find(db: &PgPool, user: Uuid) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar!("SELECT source FROM signup_sources WHERE user_id = $1", user)
        .fetch_optional(db)
        .await
}
