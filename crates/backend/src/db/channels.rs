//! A board's channels, the messages in its text channels, and who's in its
//! voice channels. Callers check the person is on the board (see
//! `api::boards::ensure_member`); these only make sure a channel belongs to
//! the board it's asked about.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use models::{
    channel::{Channel, ChannelKind, ChannelMessage, VOICE_TIMEOUT_SECS, VoiceMember},
    user::PublicUser,
    voice::MAX_IN_CALL,
};
use super::Affects;

/// Oldest first.
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT id, board_id, kind AS "kind: ChannelKind", name
           FROM board_channels WHERE board_id = $1
           ORDER BY created_at, id"#,
        board,
    )
    .fetch_all(db)
    .await
}

/// The channel, if it's on `board`.
/// The board a channel is in, if there's such a channel: for checks that
/// start from the channel alone (the gateway's).
pub async fn board_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT board_id FROM board_channels WHERE id = $1", id).fetch_optional(db).await
}

pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT id, board_id, kind AS "kind: ChannelKind", name
           FROM board_channels WHERE board_id = $1 AND id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await
}

pub async fn create(db: &PgPool, board: Uuid, kind: ChannelKind, name: &str) -> sqlx::Result<Channel> {
    sqlx::query_as!(
        Channel,
        r#"INSERT INTO board_channels (board_id, kind, name) VALUES ($1, $2, $3)
           RETURNING id, board_id, kind AS "kind: ChannelKind", name"#,
        board,
        kind as ChannelKind,
        name,
    )
    .fetch_one(db)
    .await
}

/// Deletes the channel and its messages. False if it isn't on `board`.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM board_channels WHERE board_id = $1 AND id = $2", board, id).one(db).await
}

/// Up to `limit` messages, newest first, from before `before` (a message's
/// `created_at` and id) if given. Both, since messages can share a time.
pub async fn messages(
    db: &PgPool,
    channel: Uuid,
    before: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> sqlx::Result<Vec<ChannelMessage>> {
    let (before_at, before_id) = before.unzip();
    let rows = sqlx::query!(
        r#"SELECT m.id, m.channel_id, m.body, m.created_at, u.id AS user_id, u.username, u.avatar_url
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.channel_id = $1 AND ($2::timestamptz IS NULL OR (m.created_at, m.id) < ($2, $3::uuid))
           ORDER BY m.created_at DESC, m.id DESC
           LIMIT $4"#,
        channel,
        before_at,
        before_id,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| ChannelMessage {
            id: row.id,
            channel_id: row.channel_id,
            author: PublicUser::new(row.user_id, row.username, row.avatar_url),
            body: row.body,
            created_at: row.created_at,
        })
        .collect())
}

pub async fn send(db: &PgPool, channel: Uuid, author: Uuid, body: &str) -> sqlx::Result<ChannelMessage> {
    let row = sqlx::query!(
        r#"WITH m AS (
               INSERT INTO channel_messages (channel_id, author_id, body) VALUES ($1, $2, $3)
               RETURNING id, channel_id, author_id, body, created_at
           )
           SELECT m.id, m.channel_id, m.body, m.created_at, u.id AS user_id, u.username, u.avatar_url
           FROM m JOIN users u ON u.id = m.author_id"#,
        channel,
        author,
        body,
    )
    .fetch_one(db)
    .await?;
    Ok(ChannelMessage {
        id: row.id,
        channel_id: row.channel_id,
        author: PublicUser::new(row.user_id, row.username, row.avatar_url),
        body: row.body,
        created_at: row.created_at,
    })
}

/// Deletes a message of `author`'s in `channel`. False if there's no such
/// message of theirs.
pub async fn delete_message(db: &PgPool, channel: Uuid, id: Uuid, author: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM channel_messages WHERE channel_id = $1 AND id = $2 AND author_id = $3",
        channel,
        id,
        author,
    )
    .one(db)
    .await
}

/// Everyone in one of the board's voice channels who's checked in lately,
/// by when they joined.
pub async fn voice_members(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<VoiceMember>> {
    let rows = sqlx::query!(
        r#"SELECT p.channel_id, p.muted, p.joined_at, u.id, u.username, u.avatar_url
           FROM voice_presence p
           JOIN board_channels c ON c.id = p.channel_id
           JOIN users u ON u.id = p.user_id
           WHERE c.board_id = $1 AND p.seen_at > now() - make_interval(secs => $2)
           ORDER BY p.joined_at, u.id"#,
        board,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| VoiceMember {
            channel_id: row.channel_id,
            user: PublicUser::new(row.id, row.username, row.avatar_url),
            muted: row.muted,
            joined_at: row.joined_at,
        })
        .collect())
}

/// Puts `user` in a voice channel, taking them out of any other (one at a
/// time, on any board). False, and nothing changes, if `MAX_IN_CALL` others
/// are in it already. Callers check it's a voice channel.
pub async fn join_voice(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "INSERT INTO voice_presence (user_id, channel_id)
         SELECT $1, $2
         WHERE (SELECT count(*) FROM voice_presence
                WHERE channel_id = $2 AND user_id <> $1
                  AND seen_at > now() - make_interval(secs => $4)) < $3
         ON CONFLICT (user_id) DO UPDATE
         SET channel_id = EXCLUDED.channel_id, muted = false, joined_at = now(), seen_at = now()",
        user,
        channel,
        MAX_IN_CALL as i64,
        VOICE_TIMEOUT_SECS as f64,
    )
    .one(db)
    .await
}

/// Whether `user` is in `channel`, as far as the board can see (checked in
/// lately): what lets them into its call.
pub async fn in_voice(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let row = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM voice_presence
               WHERE user_id = $1 AND channel_id = $2 AND seen_at > now() - make_interval(secs => $3)
           ) AS "in!""#,
        user,
        channel,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_one(db)
    .await?;
    Ok(row)
}

/// The browser checking in while it's in `channel`, with whether it's
/// muted. False if they're not in it (they joined another one elsewhere,
/// say), so the browser can let go too.
pub async fn voice_heartbeat(db: &PgPool, channel: Uuid, user: Uuid, muted: bool) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE voice_presence SET seen_at = now(), muted = $3 WHERE user_id = $1 AND channel_id = $2",
        user,
        channel,
        muted,
    )
    .one(db)
    .await
}

/// Takes `user` out of `channel`. Only that one: a leave that lands after
/// they've joined another (leaving and rejoining quickly) mustn't drop them
/// from the new one.
pub async fn leave_voice(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM voice_presence WHERE user_id = $1 AND channel_id = $2", user, channel)
        .execute(db)
        .await?;
    Ok(())
}

/// Takes `user` out of any of the board's voice channels, when they're
/// taken off it.
pub async fn leave_board_voice(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM voice_presence p USING board_channels c
         WHERE p.user_id = $2 AND c.id = p.channel_id AND c.board_id = $1",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Notes that `user` has read `channel` up to now, for the inbox's busy
/// channels (`db::inbox::busy_channels`).
pub async fn mark_read(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO channel_reads (user_id, channel_id) VALUES ($1, $2)
         ON CONFLICT (user_id, channel_id) DO UPDATE SET read_at = now()",
        user,
        channel,
    )
    .execute(db)
    .await?;
    Ok(())
}
