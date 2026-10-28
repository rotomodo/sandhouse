//! The two match emails (`server::match_mail`): the one reminder to finish
//! an incomplete match card (`match_reminders`), and "Tell me when one
//! joins" (`match_alerts`).

use sqlx::{PgPool, types::Uuid};

/// Reminders go to people who signed up at least this long ago…
pub const REMIND_AFTER_HOURS: i32 = 48;
/// …but not so long ago that it's out of the blue.
pub const REMIND_WITHIN_DAYS: i32 = 7;

/// Someone to email.
#[derive(Debug, PartialEq)]
pub struct Recipient {
    pub id: Uuid,
    pub email: String,
    pub username: Option<String>,
}

/// Claims the reminders due now and returns who to send them to: confirmed
/// emails, signed up `REMIND_AFTER_HOURS` to `REMIND_WITHIN_DAYS` ago, not
/// suspended, never reminded, and short of the first four screens of the
/// card (the rough cut `match_profiles::pool` makes too). Claiming first
/// means two servers never send the same one.
pub async fn claim_reminders(db: &PgPool, limit: i64) -> sqlx::Result<Vec<Recipient>> {
    sqlx::query_as!(
        Recipient,
        r#"WITH due AS (
               INSERT INTO match_reminders (user_id)
               SELECT u.id FROM users u
               LEFT JOIN user_match_profiles m ON m.user_id = u.id
               WHERE u.email_verified AND u.suspended_at IS NULL
                 AND u.created_at < now() - make_interval(hours => $1)
                 AND u.created_at > now() - make_interval(days => $2)
                 AND NOT EXISTS (SELECT 1 FROM match_reminders r WHERE r.user_id = u.id)
                 AND (m.user_id IS NULL OR m.member IS NULL OR cardinality(m.goals) = 0
                      OR cardinality(m.brings) = 0 OR m.hours IS NULL OR m.stage IS NULL OR m.ambition IS NULL)
               ORDER BY u.created_at
               LIMIT $3
               ON CONFLICT DO NOTHING
               RETURNING user_id
           )
           SELECT u.id, u.email, u.username FROM due JOIN users u ON u.id = due.user_id"#,
        REMIND_AFTER_HOURS,
        REMIND_WITHIN_DAYS,
        limit,
    )
    .fetch_all(db)
    .await
}

/// "Tell me when one joins": starts (or starts over) waiting.
pub async fn set_alert(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO match_alerts (user_id) VALUES ($1)
         ON CONFLICT (user_id) DO UPDATE SET created_at = now(), notified_at = NULL",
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

/// Everyone waiting to hear, oldest first, with a confirmed email.
pub async fn waiting_alerts(db: &PgPool, limit: i64) -> sqlx::Result<Vec<Recipient>> {
    sqlx::query_as!(
        Recipient,
        "SELECT u.id, u.email, u.username FROM match_alerts a JOIN users u ON u.id = a.user_id
         WHERE a.notified_at IS NULL AND u.email_verified AND u.suspended_at IS NULL
         ORDER BY a.created_at
         LIMIT $1",
        limit,
    )
    .fetch_all(db)
    .await
}

/// Marks their alert sent. False if someone else (another server) already
/// did, in which case don't send it.
pub async fn claim_alert(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    let claimed = sqlx::query!(
        "UPDATE match_alerts SET notified_at = now() WHERE user_id = $1 AND notified_at IS NULL",
        user,
    )
    .execute(db)
    .await?;
    Ok(claimed.rows_affected() == 1)
}
