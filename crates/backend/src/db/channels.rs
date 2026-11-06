//! A board's channels, the messages in its text channels, and who's in its
//! voice channels. Callers check the person is on the board (see
//! `api::boards::ensure_member`), and for a members-only channel or chat,
//! on it (`visible`); these only make sure a channel belongs to the board
//! it's asked about.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, types::Uuid};

use models::{
    channel::{Channel, ChannelKind, ChannelMessage, Reaction, VOICE_TIMEOUT_SECS, VoiceMember},
    user::PublicUser,
    voice::MAX_IN_CALL,
};
use super::Affects;

/// The channels the whole board sees, oldest first: not members-only ones
/// or chats (`list_for`).
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT id, board_id, kind AS "kind: ChannelKind", name, NULL::uuid[] AS members, is_chat, created_by
           FROM board_channels WHERE board_id = $1 AND NOT members_only
           ORDER BY created_at, id"#,
        board,
    )
    .fetch_all(db)
    .await
}

/// The channels and chats `viewer` sees on `board`, oldest first, the
/// members-only ones with their members.
pub async fn list_for(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT c.id, c.board_id, c.kind AS "kind: ChannelKind", c.name,
                  CASE WHEN c.members_only THEN ARRAY(
                      SELECT m.user_id FROM channel_members m WHERE m.channel_id = c.id ORDER BY m.added_at, m.user_id
                  ) END AS members,
                  c.is_chat, c.created_by
           FROM board_channels c
           WHERE c.board_id = $1 AND channel_visible(c.id, c.members_only, $2)
           ORDER BY c.created_at, c.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

/// The board a channel is in, if there's such a channel: for checks that
/// start from the channel alone (the gateway's).
pub async fn board_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT board_id FROM board_channels WHERE id = $1", id).fetch_optional(db).await
}

/// The channel, if it's on `board`, whoever may see it: callers check
/// (`visible`).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT c.id, c.board_id, c.kind AS "kind: ChannelKind", c.name,
                  CASE WHEN c.members_only THEN ARRAY(
                      SELECT m.user_id FROM channel_members m WHERE m.channel_id = c.id ORDER BY m.added_at, m.user_id
                  ) END AS members,
                  c.is_chat, c.created_by
           FROM board_channels c WHERE c.board_id = $1 AND c.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await
}

/// Whether `viewer` sees channel `id`: it's the whole board's, or they're
/// one of its members. False if there's no such channel.
pub async fn visible(db: &PgPool, id: Uuid, viewer: Uuid) -> sqlx::Result<bool> {
    let seen = sqlx::query_scalar!(
        r#"SELECT channel_visible(id, members_only, $2) AS "seen!" FROM board_channels WHERE id = $1"#,
        id,
        viewer,
    )
    .fetch_optional(db)
    .await?;
    Ok(seen.unwrap_or(false))
}

/// A channel the whole board sees. Already validated.
pub async fn create(db: &PgPool, board: Uuid, kind: ChannelKind, name: &str) -> sqlx::Result<Channel> {
    sqlx::query_as!(
        Channel,
        r#"INSERT INTO board_channels (board_id, kind, name) VALUES ($1, $2, $3)
           RETURNING id, board_id, kind AS "kind: ChannelKind", name, NULL::uuid[] AS members, is_chat, created_by"#,
        board,
        kind as ChannelKind,
        name,
    )
    .fetch_one(db)
    .await
}

/// A text channel only `members` see (`by` among them, first), or with
/// `chat`, a chat among them (whose `name` may be empty). Only the board's
/// members go on its list. Already validated.
pub async fn create_members_only(
    db: &PgPool,
    board: Uuid,
    name: &str,
    by: Uuid,
    members: &[Uuid],
    chat: bool,
) -> sqlx::Result<Channel> {
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO board_channels (board_id, kind, name, members_only, is_chat, created_by)
         VALUES ($1, 'text', $2, true, $3, $4) RETURNING id",
        board,
        name,
        chat,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!("INSERT INTO channel_members (channel_id, user_id) VALUES ($1, $2)", id, by)
        .execute(&mut *tx)
        .await?;
    add_in(&mut tx, board, id, members).await?;
    tx.commit().await?;
    Ok(find(db, board, id).await?.expect("just made"))
}

/// Adds `members` (those on the board) to a members-only channel, after
/// the others.
async fn add_in(tx: &mut sqlx::PgConnection, board: Uuid, channel: Uuid, members: &[Uuid]) -> sqlx::Result<()> {
    // One at a time, so they keep their order.
    for (n, member) in members.iter().enumerate() {
        sqlx::query!(
            "INSERT INTO channel_members (channel_id, user_id, added_at)
             SELECT $1, m.user_id, now() + make_interval(secs => $4)
             FROM board_members m WHERE m.board_id = $2 AND m.user_id = $3 AND m.joined_at IS NOT NULL
             ON CONFLICT DO NOTHING",
            channel,
            board,
            member,
            (n + 1) as f64 / 1_000_000.0,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// A chat on `board` among exactly `members` (in any order), if there is
/// one: starting a chat with the same people again opens it.
pub async fn chat_among(db: &PgPool, board: Uuid, members: &[Uuid]) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        r#"SELECT c.id FROM board_channels c
           WHERE c.board_id = $1 AND c.is_chat AND c.name = ''
             AND ARRAY(SELECT m.user_id FROM channel_members m WHERE m.channel_id = c.id ORDER BY m.user_id)
                 = ARRAY(SELECT u FROM unnest($2::uuid[]) u ORDER BY u)
           ORDER BY c.created_at
           LIMIT 1"#,
        board,
        members,
    )
    .fetch_optional(db)
    .await
}

/// Makes a members-only channel's members `members` (and keeps `by`, who
/// is changing it). False if it isn't a members-only channel on `board`.
pub async fn set_members(db: &PgPool, board: Uuid, channel: Uuid, by: Uuid, members: &[Uuid]) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let found = sqlx::query_scalar!(
        "SELECT id FROM board_channels WHERE board_id = $1 AND id = $2 AND members_only FOR UPDATE",
        board,
        channel,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if found.is_none() {
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM channel_members WHERE channel_id = $1 AND user_id <> $2 AND NOT (user_id = ANY($3))",
        channel,
        by,
        members,
    )
    .execute(&mut *tx)
    .await?;
    add_in(&mut tx, board, channel, members).await?;
    tx.commit().await?;
    Ok(true)
}

/// Makes a text channel the whole board's into one only `members` (and
/// `by`, first) see. False if it isn't a whole-board text channel on
/// `board`.
pub async fn make_members_only(db: &PgPool, board: Uuid, channel: Uuid, by: Uuid, members: &[Uuid]) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let changed = sqlx::query!(
        "UPDATE board_channels SET members_only = true
         WHERE board_id = $1 AND id = $2 AND kind = 'text' AND NOT members_only",
        board,
        channel,
    )
    .one(&mut *tx)
    .await?;
    if !changed {
        return Ok(false);
    }
    sqlx::query!(
        "INSERT INTO channel_members (channel_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        channel,
        by,
    )
    .execute(&mut *tx)
    .await?;
    add_in(&mut tx, board, channel, members).await?;
    tx.commit().await?;
    Ok(true)
}

/// Opens a members-only channel (not a chat) to the whole board. False if
/// it isn't one on `board`.
pub async fn make_whole_board(db: &PgPool, board: Uuid, channel: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let changed = sqlx::query!(
        "UPDATE board_channels SET members_only = false
         WHERE board_id = $1 AND id = $2 AND members_only AND NOT is_chat",
        board,
        channel,
    )
    .one(&mut *tx)
    .await?;
    if !changed {
        return Ok(false);
    }
    sqlx::query!("DELETE FROM channel_members WHERE channel_id = $1", channel).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

/// Adds `members` to a chat. False if it isn't a chat on `board`.
pub async fn add_to_chat(db: &PgPool, board: Uuid, channel: Uuid, members: &[Uuid]) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let found = sqlx::query_scalar!(
        "SELECT id FROM board_channels WHERE board_id = $1 AND id = $2 AND is_chat FOR UPDATE",
        board,
        channel,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if found.is_none() {
        return Ok(false);
    }
    add_in(&mut tx, board, channel, members).await?;
    tx.commit().await?;
    Ok(true)
}

/// Names a chat `name` (already validated); empty goes back to who's in
/// it. False if it isn't a chat on `board`.
pub async fn rename_chat(db: &PgPool, board: Uuid, channel: Uuid, name: &str) -> sqlx::Result<bool> {
    let renamed = sqlx::query!(
        "UPDATE board_channels SET name = $3 WHERE board_id = $1 AND id = $2 AND is_chat",
        board,
        channel,
        name,
    )
    .execute(db)
    .await?;
    Ok(renamed.rows_affected() == 1)
}

/// Takes `user` off a members-only channel or chat; a chat nobody's left
/// in goes. False if they weren't on it.
pub async fn leave(db: &PgPool, board: Uuid, channel: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let left = sqlx::query!(
        "DELETE FROM channel_members m USING board_channels c
         WHERE m.channel_id = $2 AND m.user_id = $3 AND c.id = m.channel_id AND c.board_id = $1",
        board,
        channel,
        user,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    sqlx::query!(
        "DELETE FROM board_channels c
         WHERE c.id = $1 AND c.is_chat AND NOT EXISTS (SELECT 1 FROM channel_members m WHERE m.channel_id = c.id)",
        channel,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(left)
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
        r#"SELECT m.id, m.channel_id, m.body, m.created_at, m.edited_at, u.id AS user_id, u.username, u.avatar_url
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
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut files = super::channel_files::of_messages(db, &ids).await?;
    let mut reactions = reactions_of(db, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|row| ChannelMessage {
            id: row.id,
            channel_id: row.channel_id,
            author: PublicUser::new(row.user_id, row.username, row.avatar_url),
            body: row.body,
            created_at: row.created_at,
            files: files.remove(&row.id).unwrap_or_default(),
            reactions: reactions.remove(&row.id).unwrap_or_default(),
            edited_at: row.edited_at,
        })
        .collect())
}

/// Sends a message, with `files` (`author`'s, uploaded to `channel` and
/// not yet sent) on it in that order. `None`, and nothing sent, unless all
/// of them are.
pub async fn send(
    db: &PgPool,
    channel: Uuid,
    author: Uuid,
    body: &str,
    files: &[Uuid],
) -> sqlx::Result<Option<ChannelMessage>> {
    let mut tx = db.begin().await?;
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
    .fetch_one(&mut *tx)
    .await?;
    if !files.is_empty() {
        let attached = super::channel_files::attach(&mut tx, channel, row.id, author, files).await?;
        if attached != files.len() as u64 {
            return Ok(None);
        }
    }
    super::link_sites::add(&mut *tx, &ChannelMessage::link_domains(body)).await?;
    mention(&mut tx, channel, row.id, author, body).await?;
    tx.commit().await?;
    let mut sent = super::channel_files::of_messages(db, &[row.id]).await?;
    Ok(Some(ChannelMessage {
        id: row.id,
        channel_id: row.channel_id,
        author: PublicUser::new(row.user_id, row.username, row.avatar_url),
        body: row.body,
        created_at: row.created_at,
        files: sent.remove(&row.id).unwrap_or_default(),
        reactions: Vec::new(),
        edited_at: None,
    }))
}

/// Notes who `body` @mentions (`ChannelMessage::mentioned`): members of the
/// board who see `channel`, but `author`. Their inboxes and devices hear of
/// it (see `migrations/*_channel_mentions.sql`).
async fn mention(
    tx: &mut sqlx::PgConnection,
    channel: Uuid,
    message: Uuid,
    author: Uuid,
    body: &str,
) -> sqlx::Result<()> {
    let names = ChannelMessage::mentioned(body);
    if names.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO channel_mentions (message_id, user_id)
         SELECT $1, u.id FROM board_channels c
         JOIN board_members bm ON bm.board_id = c.board_id AND bm.joined_at IS NOT NULL
         JOIN users u ON u.id = bm.user_id
         WHERE c.id = $2 AND lower(u.username) = ANY($3) AND u.id <> $4
           AND channel_visible(c.id, c.members_only, u.id)
         ON CONFLICT DO NOTHING",
        message,
        channel,
        &names,
        author,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Changes the text of a message of `author`'s in `channel` (already
/// validated) and notes when. Its text can only be emptied if it has files.
/// False if there's no such message of theirs, or it would be left empty.
/// Sites it links to are saved for their icons, as `send` does.
pub async fn edit_message(db: &PgPool, channel: Uuid, id: Uuid, author: Uuid, body: &str) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let edited = sqlx::query!(
        "UPDATE channel_messages m SET body = $4, edited_at = now()
         WHERE m.channel_id = $1 AND m.id = $2 AND m.author_id = $3
           AND ($4 <> '' OR EXISTS (SELECT 1 FROM channel_files f WHERE f.message_id = m.id))",
        channel,
        id,
        author,
        body,
    )
    .one(&mut *tx)
    .await?;
    if edited {
        super::link_sites::add(&mut *tx, &ChannelMessage::link_domains(body)).await?;
        tx.commit().await?;
    }
    Ok(edited)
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

/// The reactions on each of `messages`, each message's in the order its
/// emoji were first given, each emoji's people in the order they gave it.
async fn reactions_of(db: &PgPool, messages: &[Uuid]) -> sqlx::Result<HashMap<Uuid, Vec<Reaction>>> {
    if messages.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query!(
        r#"SELECT message_id, emoji, array_agg(user_id ORDER BY created_at, user_id) AS "users!"
           FROM channel_reactions WHERE message_id = ANY($1)
           GROUP BY message_id, emoji
           ORDER BY message_id, min(created_at), emoji"#,
        messages,
    )
    .fetch_all(db)
    .await?;
    let mut found: HashMap<Uuid, Vec<Reaction>> = HashMap::new();
    for row in rows {
        found.entry(row.message_id).or_default().push(Reaction { emoji: row.emoji, users: row.users });
    }
    Ok(found)
}

/// Puts `user`'s `emoji` (already cleaned) on a message in `channel`.
/// `None` if there's no such message there; `Some(false)`, and nothing
/// changes, if it's a new emoji on a message that has
/// `Reaction::MAX_PER_MESSAGE` already. Reacting twice is once.
pub async fn react(db: &PgPool, channel: Uuid, message: Uuid, user: Uuid, emoji: &str) -> sqlx::Result<Option<bool>> {
    // The outer SELECT sees the table as it was before the INSERT: `had`
    // is a reaction that was already there.
    let row = sqlx::query!(
        r#"WITH m AS (SELECT id FROM channel_messages WHERE id = $2 AND channel_id = $1),
           added AS (
               INSERT INTO channel_reactions (message_id, user_id, emoji)
               SELECT m.id, $3, $4 FROM m
               WHERE EXISTS (SELECT 1 FROM channel_reactions r WHERE r.message_id = m.id AND r.emoji = $4)
                  OR (SELECT count(DISTINCT r.emoji) FROM channel_reactions r WHERE r.message_id = m.id) < $5
               ON CONFLICT DO NOTHING
               RETURNING 1
           )
           SELECT EXISTS (SELECT 1 FROM m) AS "found!",
                  EXISTS (SELECT 1 FROM added) AS "added!",
                  EXISTS (
                      SELECT 1 FROM channel_reactions r JOIN m ON m.id = r.message_id
                      WHERE r.user_id = $3 AND r.emoji = $4
                  ) AS "had!""#,
        channel,
        message,
        user,
        emoji,
        Reaction::MAX_PER_MESSAGE as i64,
    )
    .fetch_one(db)
    .await?;
    Ok(row.found.then_some(row.added || row.had))
}

/// Takes `user`'s `emoji` off a message in `channel`, if it's on it.
pub async fn unreact(db: &PgPool, channel: Uuid, message: Uuid, user: Uuid, emoji: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM channel_reactions r USING channel_messages m
         WHERE r.message_id = $2 AND r.user_id = $3 AND r.emoji = $4 AND m.id = r.message_id AND m.channel_id = $1",
        channel,
        message,
        user,
        emoji,
    )
    .execute(db)
    .await?;
    Ok(())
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
