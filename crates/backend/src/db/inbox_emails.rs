//! Emails about inbox notices left unopened (`inbox_emails`): who's due
//! one, claiming what it tells of, and unsubscribing. See
//! `migrations/*_inbox_emails.sql`.

use sqlx::{PgPool, types::Uuid};

use super::push::NoticeRow;

/// A notice counts as unopened once it's waited this long, in hours.
pub const AFTER_HOURS: i32 = 24;
/// Notices older than this, in days, are never emailed about.
pub const WITHIN_DAYS: i32 = 7;
/// At most one email per person this often, in hours.
pub const EVERY_HOURS: i32 = 24;

/// One email's worth: who to, the token its unsubscribe link carries, and
/// the notices it tells of, newest first.
#[derive(Debug, Clone)]
pub struct Digest {
    pub email: String,
    pub token: Uuid,
    pub notices: Vec<NoticeRow>,
}

/// Up to `limit` people due an email: with an unread notice not emailed
/// about, older than `AFTER_HOURS` and newer than `WITHIN_DAYS`; an
/// account with a confirmed address that hasn't turned them off, and
/// hasn't had one in `EVERY_HOURS`.
pub async fn due(db: &PgPool, limit: i64) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        r#"SELECT DISTINCT n.user_id AS "user_id!"
           FROM notifications n
           JOIN users u ON u.id = n.user_id
           LEFT JOIN inbox_emails e ON e.user_id = n.user_id
           WHERE n.read_at IS NULL AND n.emailed_at IS NULL
             AND n.created_at < now() - make_interval(hours => $1)
             AND n.created_at > now() - make_interval(days => $2)
             AND u.email_verified AND NOT u.is_guest AND NOT u.is_app AND u.email <> ''
             AND COALESCE(e.enabled, true)
             AND (e.last_sent_at IS NULL OR e.last_sent_at < now() - make_interval(hours => $3))
           LIMIT $4"#,
        AFTER_HOURS,
        WITHIN_DAYS,
        EVERY_HOURS,
        limit,
    )
    .fetch_all(db)
    .await
}

/// Claims `user`'s email, in one transaction: marks every notice `due`
/// counts as emailed about and notes the email as sent, so running this
/// twice (two job processes in a handover) sends one. `None` if they're
/// not due one any more (turned it off, had one, or opened the inbox).
/// Notices about people either side has blocked, or work items they can't
/// see now, are marked but left out, as the inbox leaves them out; with
/// nothing else, there's still nothing to send.
pub async fn claim(db: &PgPool, user: Uuid) -> sqlx::Result<Option<Digest>> {
    let mut tx = db.begin().await?;
    sqlx::query!("INSERT INTO inbox_emails (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING", user)
        .execute(&mut *tx)
        .await?;
    let settings = sqlx::query!(
        r#"SELECT e.token, u.email,
                  (e.enabled AND (e.last_sent_at IS NULL OR e.last_sent_at < now() - make_interval(hours => $2)))
                      AS "due!"
           FROM inbox_emails e JOIN users u ON u.id = e.user_id
           WHERE e.user_id = $1
           FOR UPDATE OF e"#,
        user,
        EVERY_HOURS,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !settings.due {
        return Ok(None);
    }

    let claimed = sqlx::query_scalar!(
        "UPDATE notifications SET emailed_at = now()
         WHERE user_id = $1 AND read_at IS NULL AND emailed_at IS NULL
           AND created_at < now() - make_interval(hours => $2)
           AND created_at > now() - make_interval(days => $3)
         RETURNING id",
        user,
        AFTER_HOURS,
        WITHIN_DAYS,
    )
    .fetch_all(&mut *tx)
    .await?;
    if claimed.is_empty() {
        tx.commit().await?;
        return Ok(None);
    }

    let rows = sqlx::query!(
        r#"SELECT n.kind, n.user_id, n.created_at, a.username AS "who?", b.id AS board_id, b.name AS board_name,
                  w.number AS "work_item_number?", w.title AS "work_item_title?", mt.title AS "meeting_title?"
           FROM notifications n
           JOIN boards b ON b.id = n.board_id
           LEFT JOIN users a ON a.id = n.actor_id
           LEFT JOIN work_items w ON w.id = n.work_item_id
           LEFT JOIN board_meetings mt ON mt.id = n.meeting_id
           WHERE n.id = ANY($2)
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $1 AND ub.blocked_id = n.actor_id)
                    OR (ub.blocker_id = n.actor_id AND ub.blocked_id = $1))
             AND NOT EXISTS (
                 SELECT 1 FROM spaces ws
                 WHERE ws.id = w.space_id AND NOT space_visible(ws.id, ws.private_to, ws.members_only, $1))
           ORDER BY n.created_at DESC, n.id"#,
        user,
        &claimed,
    )
    .fetch_all(&mut *tx)
    .await?;
    if rows.is_empty() {
        tx.commit().await?;
        return Ok(None);
    }

    sqlx::query!("UPDATE inbox_emails SET last_sent_at = now() WHERE user_id = $1", user).execute(&mut *tx).await?;
    tx.commit().await?;

    let notices = rows
        .into_iter()
        .map(|row| NoticeRow {
            user_id: row.user_id,
            created_at: row.created_at,
            who: row.who,
            kind: Some(row.kind),
            board_id: Some(row.board_id),
            board_name: Some(row.board_name),
            work_item_number: row.work_item_number,
            work_item_title: row.work_item_title,
            meeting_title: row.meeting_title,
            ..NoticeRow::default()
        })
        .collect();
    Ok(Some(Digest { email: settings.email, token: settings.token, notices }))
}

/// Turns off the emails of whoever `token` is theirs: they followed an
/// unsubscribe link. Whether the token was anyone's.
pub async fn unsubscribe(db: &PgPool, token: Uuid) -> sqlx::Result<bool> {
    let done = sqlx::query!("UPDATE inbox_emails SET enabled = false WHERE token = $1", token).execute(db).await?;
    Ok(done.rows_affected() > 0)
}

/// Whether `user` gets the emails (on, unless they turned them off).
pub async fn enabled(db: &PgPool, user: Uuid) -> sqlx::Result<bool> {
    let enabled =
        sqlx::query_scalar!("SELECT enabled FROM inbox_emails WHERE user_id = $1", user).fetch_optional(db).await?;
    Ok(enabled.unwrap_or(true))
}

/// Turns `user`'s emails on or off, from Preferences.
pub async fn set_enabled(db: &PgPool, user: Uuid, enabled: bool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO inbox_emails (user_id, enabled) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET enabled = EXCLUDED.enabled",
        user,
        enabled,
    )
    .execute(db)
    .await?;
    Ok(())
}
