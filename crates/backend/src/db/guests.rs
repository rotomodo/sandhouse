//! Guests: someone who started a board without signing in (`User::is_guest`,
//! and the `guests` migration for the whole story).

use models::user::User;
use sqlx::{Acquire, PgExecutor, PgPool, Postgres, types::Uuid};

/// How long a guest's session lasts. Their boards live only on this one
/// device, so it's long; the daily sweep (`sweep`) deletes guests whose
/// session has run out.
pub const SESSION_DAYS: i32 = 365;

/// A new guest.
pub async fn create(db: impl PgExecutor<'_>) -> sqlx::Result<User> {
    sqlx::query_as!(User, "INSERT INTO users (email, is_guest) VALUES ('', true) RETURNING *").fetch_one(db).await
}

/// Starts a board for `guest` (`boards::create`), private and by invite
/// only: nobody else can reach it until they sign in and say otherwise.
/// One transaction, so it's never public for a moment.
pub async fn create_board(db: impl Acquire<'_, Database = Postgres>, guest: Uuid, name: &str) -> sqlx::Result<Uuid> {
    let mut tx = db.begin().await?;
    let id = super::boards::create(&mut *tx, guest, name).await?;
    sqlx::query!("UPDATE boards SET visibility = 'private', join_policy = 'invite' WHERE id = $1", id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

/// Moves everything `guest` made to `account` and deletes the guest; for
/// signing in or up on a guest's device.
pub async fn merge(db: &PgPool, guest: Uuid, account: Uuid) -> sqlx::Result<()> {
    sqlx::query!("SELECT merge_guest($1, $2)", guest, account).execute(db).await?;
    Ok(())
}

/// Deletes guests no session signs in any more (expired, or the browser
/// went away a year ago), and with them their boards. Returns how many.
pub async fn sweep(db: &PgPool) -> sqlx::Result<u64> {
    let result = sqlx::query!(
        "DELETE FROM users u
         WHERE u.is_guest
           AND u.created_at < now() - interval '1 day'
           AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.user_id = u.id AND s.expires_at > now())",
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
