//! Notifications outside the app (`push`): the iOS devices to push to
//! (`push_devices`), and what's worth telling people about
//! (`push_notices`, which triggers fill; see `migrations/*_push.sql`).

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

/// An iOS device to push to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub token: String,
    pub sandbox: bool,
}

/// Keeps `token` as `user`'s device for as long as the session
/// (`session_hash`) lasts. A device someone else signed in on before is
/// theirs no more.
pub async fn register_device(
    db: &PgPool,
    token: &str,
    user: Uuid,
    session_hash: &[u8],
    sandbox: bool,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO push_devices (token, user_id, session_hash, sandbox) VALUES ($1, $2, $3, $4)
         ON CONFLICT (token) DO UPDATE
             SET user_id = EXCLUDED.user_id, session_hash = EXCLUDED.session_hash,
                 sandbox = EXCLUDED.sandbox, created_at = now()",
        token,
        user,
        session_hash,
        sandbox,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Stops pushing to `token`: the app turned notifications off, or APNs
/// says the token's dead.
pub async fn forget_device(db: &PgPool, token: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM push_devices WHERE token = $1", token).execute(db).await?;
    Ok(())
}

/// Stops pushing to `token` if it's `user`'s device: they turned
/// notifications off in the app. Someone else's is left alone.
pub async fn forget_own_device(db: &PgPool, token: &str, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM push_devices WHERE token = $1 AND user_id = $2", token, user).execute(db).await?;
    Ok(())
}

/// `user`'s iOS devices.
pub async fn devices(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<Device>> {
    sqlx::query_as!(Device, "SELECT token, sandbox FROM push_devices WHERE user_id = $1", user).fetch_all(db).await
}

/// A `push_notices` row with what it takes to say it (`push::render`).
/// One group of fields is filled in, as the row's kind is (a channel
/// message also fills in `message`, and on a board `board_id` and
/// `board_name`; a direct chat's, `conversation_id` and `request`).
#[derive(Debug, Clone, Default)]
pub struct NoticeRow {
    pub id: i64,
    pub user_id: Uuid,
    pub created_at: DateTime<Utc>,
    /// Whoever it's about: the sender, the actor, who asked to be friends.
    /// `None` without a username (or a deleted account).
    pub who: Option<String>,
    /// Seen already, in the app or on the web: not worth a push.
    pub read: bool,

    // A message in a direct chat: its id (the channel's), with the
    // channel's fields below filled in too.
    pub conversation_id: Option<Uuid>,
    /// A message's text, in a direct chat or a board's channel.
    pub message: Option<String>,
    /// The direct chat is still a message request for them.
    pub request: bool,

    // A notice.
    pub kind: Option<String>,
    pub board_id: Option<Uuid>,
    pub board_name: Option<String>,
    pub work_item_number: Option<i32>,
    pub work_item_title: Option<String>,
    pub meeting_title: Option<String>,

    // A friend request: `who` asked.
    pub friend: bool,

    // A message in a text channel or chat: `who` sent it.
    pub channel_id: Option<Uuid>,
    /// Its name; empty for a chat without one.
    pub channel_name: Option<String>,
    pub channel_is_chat: bool,
    /// For a reply in a thread, the message it's under.
    pub channel_thread_id: Option<Uuid>,
}

/// The rows not pushed yet, oldest first, at most `limit`.
pub async fn unpushed(db: &PgPool, limit: i64) -> sqlx::Result<Vec<NoticeRow>> {
    sqlx::query_as!(
        NoticeRow,
        r#"SELECT p.id, p.user_id, p.created_at,
                  COALESCE(actor.username, friend.username, author.username) AS who,
                  (n.read_at IS NOT NULL
                   OR (p.friend_id IS NOT NULL AND f.accepted_at IS NOT NULL)
                   OR COALESCE(CASE WHEN chm.thread_id IS NULL THEN cr.read_at ELSE tr.read_at END >= chm.created_at, false))
                      AS "read!",
                  (CASE WHEN ch.board_id IS NULL THEN ch.id END) AS "conversation_id?", chm.body AS "message?",
                  (dm.user_id IS NOT NULL AND dm.accepted_at IS NULL) AS "request!",
                  n.kind AS "kind?", b.id AS "board_id?", b.name AS "board_name?",
                  wi.number AS "work_item_number?", wi.title AS "work_item_title?", mt.title AS "meeting_title?",
                  (p.friend_id IS NOT NULL) AS "friend!",
                  ch.id AS "channel_id?", ch.name AS "channel_name?", COALESCE(ch.is_chat, false) AS "channel_is_chat!",
                  chm.thread_id AS "channel_thread_id?"
           FROM push_notices p
           LEFT JOIN notifications n ON n.id = p.notification_id
           LEFT JOIN users actor ON actor.id = n.actor_id
           LEFT JOIN channel_messages chm ON chm.id = p.channel_message_id
           LEFT JOIN users author ON author.id = chm.author_id
           LEFT JOIN board_channels ch ON ch.id = chm.channel_id
           LEFT JOIN channel_members dm ON ch.board_id IS NULL AND dm.channel_id = ch.id AND dm.user_id = p.user_id
           LEFT JOIN channel_reads cr ON cr.channel_id = chm.channel_id AND cr.user_id = p.user_id
           LEFT JOIN thread_reads tr ON tr.thread_id = chm.thread_id AND tr.user_id = p.user_id
           LEFT JOIN boards b ON b.id = COALESCE(n.board_id, ch.board_id)
           LEFT JOIN work_items wi ON wi.id = n.work_item_id
           LEFT JOIN board_meetings mt ON mt.id = n.meeting_id
           LEFT JOIN users friend ON friend.id = p.friend_id
           LEFT JOIN friendships f
               ON f.user_low = LEAST(p.user_id, p.friend_id) AND f.user_high = GREATEST(p.user_id, p.friend_id)
           WHERE p.pushed_at IS NULL
           ORDER BY p.id
           LIMIT $1"#,
        limit,
    )
    .fetch_all(db)
    .await
}

/// `user`'s rows after `after`, from the last `minutes`, oldest first: what
/// a desktop app hasn't shown yet.
pub async fn recent(db: &PgPool, user: Uuid, after: i64, minutes: i32) -> sqlx::Result<Vec<NoticeRow>> {
    sqlx::query_as!(
        NoticeRow,
        r#"SELECT p.id, p.user_id, p.created_at,
                  COALESCE(actor.username, friend.username, author.username) AS who,
                  (n.read_at IS NOT NULL
                   OR (p.friend_id IS NOT NULL AND f.accepted_at IS NOT NULL)
                   OR COALESCE(CASE WHEN chm.thread_id IS NULL THEN cr.read_at ELSE tr.read_at END >= chm.created_at, false))
                      AS "read!",
                  (CASE WHEN ch.board_id IS NULL THEN ch.id END) AS "conversation_id?", chm.body AS "message?",
                  (dm.user_id IS NOT NULL AND dm.accepted_at IS NULL) AS "request!",
                  n.kind AS "kind?", b.id AS "board_id?", b.name AS "board_name?",
                  wi.number AS "work_item_number?", wi.title AS "work_item_title?", mt.title AS "meeting_title?",
                  (p.friend_id IS NOT NULL) AS "friend!",
                  ch.id AS "channel_id?", ch.name AS "channel_name?", COALESCE(ch.is_chat, false) AS "channel_is_chat!",
                  chm.thread_id AS "channel_thread_id?"
           FROM push_notices p
           LEFT JOIN notifications n ON n.id = p.notification_id
           LEFT JOIN users actor ON actor.id = n.actor_id
           LEFT JOIN channel_messages chm ON chm.id = p.channel_message_id
           LEFT JOIN users author ON author.id = chm.author_id
           LEFT JOIN board_channels ch ON ch.id = chm.channel_id
           LEFT JOIN channel_members dm ON ch.board_id IS NULL AND dm.channel_id = ch.id AND dm.user_id = p.user_id
           LEFT JOIN channel_reads cr ON cr.channel_id = chm.channel_id AND cr.user_id = p.user_id
           LEFT JOIN thread_reads tr ON tr.thread_id = chm.thread_id AND tr.user_id = p.user_id
           LEFT JOIN boards b ON b.id = COALESCE(n.board_id, ch.board_id)
           LEFT JOIN work_items wi ON wi.id = n.work_item_id
           LEFT JOIN board_meetings mt ON mt.id = n.meeting_id
           LEFT JOIN users friend ON friend.id = p.friend_id
           LEFT JOIN friendships f
               ON f.user_low = LEAST(p.user_id, p.friend_id) AND f.user_high = GREATEST(p.user_id, p.friend_id)
           WHERE p.user_id = $1 AND p.id > $2 AND p.created_at > now() - make_interval(mins => $3)
           ORDER BY p.id
           LIMIT 20"#,
        user,
        after,
        minutes,
    )
    .fetch_all(db)
    .await
}

/// The newest row of `user`'s, or 0: where a desktop app starts from, so it
/// doesn't show what came before it opened.
pub async fn latest_id(db: &PgPool, user: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT COALESCE(max(id), 0) AS "id!" FROM push_notices WHERE user_id = $1"#, user)
        .fetch_one(db)
        .await
}

/// Marks rows handled by the push job.
pub async fn mark_pushed(db: &PgPool, ids: &[i64]) -> sqlx::Result<()> {
    sqlx::query!("UPDATE push_notices SET pushed_at = now() WHERE id = ANY($1)", ids).execute(db).await?;
    Ok(())
}

/// Deletes rows older than `days`; nothing reads them after the first
/// minutes.
pub async fn prune(db: &PgPool, days: i32) -> sqlx::Result<u64> {
    let done = sqlx::query!("DELETE FROM push_notices WHERE created_at < now() - make_interval(days => $1)", days)
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}
