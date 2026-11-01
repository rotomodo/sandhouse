//! The "Tell me when one joins" email (`server::match_mail`,
//! `match_alerts`).

use sqlx::{PgPool, types::Uuid};

use super::Affects;

/// Someone to email.
#[derive(Debug, PartialEq)]
pub struct Recipient {
    pub id: Uuid,
    pub email: String,
    pub username: Option<String>,
}

/// "Tell me when one joins": starts (or starts over) waiting.
pub async fn set_alert(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO match_alerts (user_id) VALUES ($1)
         ON CONFLICT (user_id) DO UPDATE SET created_at = now(), notified_at = NULL, checked_at = NULL",
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Whether they're waiting to hear.
pub async fn alert_waiting(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM match_alerts WHERE user_id = $1 AND notified_at IS NULL) AS "waiting!""#,
        user,
    )
    .fetch_one(db)
    .await
}

/// People waiting to hear whose matches may have changed: never checked,
/// or some match card (theirs included) saved since the last check. Least
/// recently checked first, with a confirmed email.
pub async fn alerts_to_check(db: &PgPool, limit: i64) -> sqlx::Result<Vec<Recipient>> {
    sqlx::query_as!(
        Recipient,
        "SELECT u.id, u.email, u.username FROM match_alerts a JOIN users u ON u.id = a.user_id
         WHERE a.notified_at IS NULL AND u.email_verified AND u.suspended_at IS NULL
           AND (a.checked_at IS NULL
                OR EXISTS (SELECT 1 FROM user_match_profiles m WHERE m.updated_at > a.checked_at))
         ORDER BY a.checked_at NULLS FIRST, a.created_at
         LIMIT $1",
        limit,
    )
    .fetch_all(db)
    .await
}

/// Notes that their matches were just looked at, so they wait until a card
/// changes and go behind everyone not yet looked at.
pub async fn checked_alert(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE match_alerts SET checked_at = now() WHERE user_id = $1", user).execute(db).await?;
    Ok(())
}

/// Marks their alert sent. False if someone else (another server) already
/// did, in which case don't send it.
pub async fn claim_alert(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE match_alerts SET notified_at = now() WHERE user_id = $1 AND notified_at IS NULL", user)
        .one(db)
        .await
}
