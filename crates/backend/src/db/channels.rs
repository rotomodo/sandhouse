//! A board's channels, the messages in its text channels, and who's in its
//! voice channels. The messages part is every chat's: direct chats (on no
//! board, `db::direct`) keep their messages here too. Callers check the
//! person may (`actions::Actor::chat`); these only make sure a channel
//! belongs to the board it's asked about.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{Acquire, PgExecutor, PgPool, Postgres, types::Uuid};

use super::Affects;
use models::{
    channel::{
        Channel, ChannelKind, ChannelMessage, MAX_PINS, Reaction, THREAD_FACES, TYPING_SECS, ThreadSummary,
        VOICE_TIMEOUT_SECS, VoiceMember,
    },
    user::PublicUser,
    voice::{MAX_IN_CALL, VoiceDevice},
};

/// The channels the whole board sees, oldest first: not members-only ones
/// or chats (`list_for`).
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<Channel>> {
    listed(db, board, None).await
}

/// The channels and chats `viewer` sees on `board`, oldest first, the
/// members-only ones with their members.
pub async fn list_for(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Channel>> {
    listed(db, board, Some(viewer)).await
}

/// `list_for`; with no viewer, nobody's a member of anything, so only the
/// whole board's channels are left (`list`).
async fn listed(db: &PgPool, board: Uuid, viewer: Option<Uuid>) -> sqlx::Result<Vec<Channel>> {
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

/// The channel or chat, on whichever board or none, whoever may see it:
/// for checks that start from the channel alone (`Actor::chat`).
pub async fn find_any(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Channel>> {
    found(db, None, id).await
}

/// The channel, if it's on `board`, whoever may see it: callers check
/// (`visible`).
pub async fn find(db: impl PgExecutor<'_>, board: Uuid, id: Uuid) -> sqlx::Result<Option<Channel>> {
    found(db, Some(board), id).await
}

/// Channel `id`, if it's on `board` (any board or none, for `None`).
async fn found(db: impl PgExecutor<'_>, board: Option<Uuid>, id: Uuid) -> sqlx::Result<Option<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"SELECT c.id, c.board_id, c.kind AS "kind: ChannelKind", c.name,
                  CASE WHEN c.members_only THEN ARRAY(
                      SELECT m.user_id FROM channel_members m WHERE m.channel_id = c.id ORDER BY m.added_at, m.user_id
                  ) END AS members,
                  c.is_chat, c.created_by
           FROM board_channels c WHERE c.id = $1 AND ($2::uuid IS NULL OR c.board_id = $2)"#,
        id,
        board,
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
    let id = insert_members_only(&mut tx, board, name, by, members, chat).await?;
    let made = find(&mut *tx, board, id).await?.ok_or(sqlx::Error::RowNotFound)?;
    tx.commit().await?;
    Ok(made)
}

/// `create_members_only`'s writes, in a transaction of the caller's; the
/// new channel's id.
async fn insert_members_only(
    tx: &mut sqlx::PgConnection,
    board: Uuid,
    name: &str,
    by: Uuid,
    members: &[Uuid],
    chat: bool,
) -> sqlx::Result<Uuid> {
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
    sqlx::query!("INSERT INTO channel_members (channel_id, user_id) VALUES ($1, $2)", id, by).execute(&mut *tx).await?;
    add_in(tx, board, id, members).await?;
    Ok(id)
}

/// A chat on `board` between `by` and `members` (those of them on the
/// board), called `name`; with no name, the one already among exactly
/// them if there is one. `None` if none of `members` is on the board: no
/// chat with nobody. Already validated; `members` leaves out `by`.
pub async fn start_chat(
    db: &PgPool,
    board: Uuid,
    by: Uuid,
    name: &str,
    members: &[Uuid],
) -> sqlx::Result<Option<Channel>> {
    let mut tx = db.begin().await?;
    if name.is_empty() {
        let everyone: Vec<Uuid> = members.iter().copied().chain([by]).collect();
        if let Some(id) = chat_among(&mut *tx, board, &everyone).await? {
            return find(&mut *tx, board, id).await;
        }
    }
    let anyone = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM board_members
               WHERE board_id = $1 AND user_id = ANY($2) AND user_id <> $3 AND joined_at IS NOT NULL
           ) AS "anyone!""#,
        board,
        members,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !anyone {
        return Ok(None);
    }
    let id = insert_members_only(&mut tx, board, name, by, members, true).await?;
    let chat = find(&mut *tx, board, id).await?;
    tx.commit().await?;
    Ok(chat)
}

/// Adds `members` (those on the board) to a members-only channel, after
/// the others, in the order given.
async fn add_in(tx: &mut sqlx::PgConnection, board: Uuid, channel: Uuid, members: &[Uuid]) -> sqlx::Result<()> {
    // A microsecond apart, so they keep their order; someone listed twice
    // goes where they first appear.
    sqlx::query!(
        "INSERT INTO channel_members (channel_id, user_id, added_at)
         SELECT $1, m.user_id, now() + make_interval(secs => i.n::float8 / 1000000)
         FROM (SELECT user_id, min(n) AS n FROM unnest($3::uuid[]) WITH ORDINALITY AS u (user_id, n) GROUP BY user_id) i
         JOIN board_members m ON m.board_id = $2 AND m.user_id = i.user_id AND m.joined_at IS NOT NULL
         ON CONFLICT DO NOTHING",
        channel,
        board,
        members,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// A chat on `board` among exactly `members` (in any order), if there is
/// one: starting a chat with the same people again opens it.
pub async fn chat_among(db: impl PgExecutor<'_>, board: Uuid, members: &[Uuid]) -> sqlx::Result<Option<Uuid>> {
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
pub async fn make_members_only(
    db: &PgPool,
    board: Uuid,
    channel: Uuid,
    by: Uuid,
    members: &[Uuid],
) -> sqlx::Result<bool> {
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

/// Opens a members-only channel (not a chat) to the whole board, and
/// returns it as it is now. `None` if it isn't one on `board`.
pub async fn make_whole_board(db: &PgPool, board: Uuid, channel: Uuid) -> sqlx::Result<Option<Channel>> {
    let mut tx = db.begin().await?;
    let changed = sqlx::query_as!(
        Channel,
        r#"UPDATE board_channels SET members_only = false
           WHERE board_id = $1 AND id = $2 AND members_only AND NOT is_chat
           RETURNING id, board_id, kind AS "kind: ChannelKind", name, NULL::uuid[] AS members, is_chat, created_by"#,
        board,
        channel,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(changed) = changed else {
        return Ok(None);
    };
    sqlx::query!("DELETE FROM channel_members WHERE channel_id = $1", channel).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(changed))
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
/// it. Returns the chat as it is now; `None` if it isn't a chat on `board`.
pub async fn rename_chat(db: &PgPool, board: Uuid, channel: Uuid, name: &str) -> sqlx::Result<Option<Channel>> {
    sqlx::query_as!(
        Channel,
        r#"UPDATE board_channels c SET name = $3
           WHERE c.board_id = $1 AND c.id = $2 AND c.is_chat
           RETURNING c.id, c.board_id, c.kind AS "kind: ChannelKind", c.name,
                     CASE WHEN c.members_only THEN ARRAY(
                         SELECT m.user_id FROM channel_members m WHERE m.channel_id = c.id ORDER BY m.added_at, m.user_id
                     ) END AS members,
                     c.is_chat, c.created_by"#,
        board,
        channel,
        name,
    )
    .fetch_optional(db)
    .await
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
    .one(&mut *tx)
    .await?;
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

/// A message as read from `channel_messages`, before its files, reactions
/// and thread are added (`complete`).
struct Row {
    id: Uuid,
    channel_id: Uuid,
    thread_id: Option<Uuid>,
    body: String,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    deleted_at: Option<DateTime<Utc>>,
    pinned_at: Option<DateTime<Utc>>,
    pinned_by: Option<Uuid>,
    user_id: Uuid,
    username: Option<String>,
    avatar_url: Option<String>,
    is_app: bool,
}

/// `rows` as messages, with their files, reactions and replies, looked up
/// at once. A message may be among them twice (a thread's message, also
/// in the page it opened with).
async fn complete(db: &PgPool, rows: Vec<Row>) -> sqlx::Result<Vec<ChannelMessage>> {
    let mut ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    ids.sort_unstable();
    ids.dedup();
    let (files, reactions, threads) =
        tokio::try_join!(super::channel_files::of_messages(db, &ids), reactions_of(db, &ids), threads_of(db, &ids))?;
    Ok(rows
        .into_iter()
        .map(|row| ChannelMessage {
            id: row.id,
            channel_id: row.channel_id,
            author: PublicUser::new(row.user_id, row.username, row.avatar_url),
            body: row.body,
            created_at: row.created_at,
            files: files.get(&row.id).cloned().unwrap_or_default(),
            reactions: reactions.get(&row.id).cloned().unwrap_or_default(),
            edited_at: row.edited_at,
            thread_id: row.thread_id,
            thread: threads.get(&row.id).cloned(),
            deleted: row.deleted_at.is_some(),
            pinned_at: row.pinned_at,
            pinned_by: row.pinned_by,
            from_app: row.is_app,
        })
        .collect())
}

/// Up to `limit` of the channel's messages (not replies in threads), newest
/// first, from before `before` (a message's `created_at` and id) if given.
/// Both, since messages can share a time.
pub async fn messages(
    db: &PgPool,
    channel: Uuid,
    before: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> sqlx::Result<Vec<ChannelMessage>> {
    let rows = message_rows(db, channel, before, limit).await?;
    complete(db, rows).await
}

/// `messages`' rows. With no `before`, the cursor is past every message,
/// so the newest page and an older one are one query, and both walk
/// `channel_messages_page` from where they start.
async fn message_rows(
    db: &PgPool,
    channel: Uuid,
    before: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> sqlx::Result<Vec<Row>> {
    let (before_at, before_id) = before.unzip();
    sqlx::query_as!(
        Row,
        r#"SELECT m.id, m.channel_id, m.thread_id, m.body, m.created_at, m.edited_at, m.deleted_at,
                  m.pinned_at, m.pinned_by,
                  u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.channel_id = $1 AND m.thread_id IS NULL
             AND (m.created_at, m.id)
                 < (COALESCE($2, 'infinity'::timestamptz), COALESCE($3, 'ffffffff-ffff-ffff-ffff-ffffffffffff'::uuid))
           ORDER BY m.created_at DESC, m.id DESC
           LIMIT $4"#,
        channel,
        before_at,
        before_id,
        limit,
    )
    .fetch_all(db)
    .await
}

/// What a chat opens on (`open`).
#[derive(Debug)]
pub struct Opened {
    /// When they'd last read it, before this.
    pub read_at: Option<DateTime<Utc>>,
    /// Its newest messages, newest first.
    pub messages: Vec<ChannelMessage>,
    /// The thread asked for, as `thread` gives it, if it's there.
    pub thread: Option<(ChannelMessage, Vec<ChannelMessage>)>,
}

/// `user`'s view of `channel` as they open it: when they'd last read it,
/// up to `limit` of its newest messages (as `messages`) and, with
/// `thread`, that thread (as `thread`). With `mark`, it's read now, and so
/// is the thread, if there. Two rounds of statements at once: the read, the
/// page and the thread's rows; then what's on all their messages, and
/// marking the thread.
pub async fn open(
    db: &PgPool,
    channel: Uuid,
    user: Uuid,
    thread: Option<Uuid>,
    mark: bool,
    limit: i64,
) -> sqlx::Result<Opened> {
    let read = async { if mark { read_and_mark(db, channel, user).await } else { read_at(db, channel, user).await } };
    let threaded = async {
        match thread {
            Some(root) => thread_rows(db, channel, root).await,
            None => Ok(Vec::new()),
        }
    };
    let (read_at, rows, mut in_thread) = tokio::try_join!(read, message_rows(db, channel, None, limit), threaded)?;
    // Only a message that isn't a reply has a thread.
    let found = thread.filter(|root| in_thread.first().is_some_and(|first| first.id == *root));
    if found.is_none() {
        in_thread.clear();
    }
    let marking = async {
        match found {
            Some(root) if mark => mark_thread_read(db, root, user).await,
            _ => Ok(()),
        }
    };
    let page = rows.len();
    let (all, ()) = tokio::try_join!(complete(db, rows.into_iter().chain(in_thread).collect()), marking)?;
    let mut all = all.into_iter();
    let messages = all.by_ref().take(page).collect();
    let thread = all.next().map(|root| (root, all.collect()));
    Ok(Opened { read_at, messages, thread })
}

/// The most replies a thread shows.
pub const THREAD_LIMIT: i64 = 1000;

/// A message in `channel` that isn't a reply, and the replies under it,
/// oldest first (at most `THREAD_LIMIT`). `None` if there's no such
/// message.
pub async fn thread(
    db: &PgPool,
    channel: Uuid,
    root: Uuid,
) -> sqlx::Result<Option<(ChannelMessage, Vec<ChannelMessage>)>> {
    let rows = thread_rows(db, channel, root).await?;
    let mut all = complete(db, rows).await?.into_iter();
    match all.next() {
        Some(first) if first.id == root => Ok(Some((first, all.collect()))),
        _ => Ok(None),
    }
}

/// `thread`'s rows: the message first, if it's there, then its replies.
async fn thread_rows(db: &PgPool, channel: Uuid, root: Uuid) -> sqlx::Result<Vec<Row>> {
    sqlx::query_as!(
        Row,
        r#"SELECT m.id, m.channel_id, m.thread_id, m.body, m.created_at, m.edited_at, m.deleted_at,
                  m.pinned_at, m.pinned_by,
                  u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.channel_id = $1 AND ((m.id = $2 AND m.thread_id IS NULL) OR m.thread_id = $2)
           ORDER BY (m.thread_id IS NOT NULL), m.created_at, m.id
           LIMIT $3"#,
        channel,
        root,
        THREAD_LIMIT + 1,
    )
    .fetch_all(db)
    .await
}

/// How many replies each of `messages` has, when the last came, and who
/// wrote the latest (`THREAD_FACES` of them); only those with any.
async fn threads_of(db: &PgPool, messages: &[Uuid]) -> sqlx::Result<HashMap<Uuid, ThreadSummary>> {
    if messages.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query!(
        r#"SELECT t.thread_id AS "thread_id!", t.count AS "count!", t.last_at AS "last_at!",
                  u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM (
               SELECT r.thread_id, r.author_id, max(r.created_at) AS authored_at,
                      (sum(count(*)) OVER (PARTITION BY r.thread_id))::bigint AS count,
                      max(max(r.created_at)) OVER (PARTITION BY r.thread_id) AS last_at,
                      row_number() OVER (PARTITION BY r.thread_id ORDER BY max(r.created_at) DESC) AS n
               FROM channel_messages r
               WHERE r.thread_id = ANY($1)
               GROUP BY r.thread_id, r.author_id
           ) t
           JOIN users u ON u.id = t.author_id
           WHERE t.n <= $2
           ORDER BY t.thread_id, t.n"#,
        messages,
        THREAD_FACES as i64,
    )
    .fetch_all(db)
    .await?;
    let mut found: HashMap<Uuid, ThreadSummary> = HashMap::new();
    for row in rows {
        let summary = found.entry(row.thread_id).or_insert_with(|| ThreadSummary {
            count: row.count,
            last_at: row.last_at,
            people: Vec::new(),
        });
        summary.people.push(PublicUser::new(row.user_id, row.username, row.avatar_url));
    }
    Ok(found)
}

/// Why a message wasn't sent (`send_in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSent {
    /// A file is someone else's, elsewhere, or sent already.
    Files,
    /// There's no such message in the channel to reply to, or it's a reply
    /// itself.
    Thread,
}

/// Sends a message, with `files` (`author`'s, uploaded to `channel` and
/// not yet sent) on it in that order. `None`, and nothing sent, unless all
/// of them are. For a reply in a thread, `send_in`.
pub async fn send(
    db: &PgPool,
    channel: Uuid,
    author: Uuid,
    body: &str,
    files: &[Uuid],
) -> sqlx::Result<Option<ChannelMessage>> {
    Ok(send_in(db, channel, None, author, body, files).await?.ok())
}

/// `send`, or with `thread`, a reply under that message: those in the
/// thread hear of it (`follow`), and it's read for `author`.
pub async fn send_in(
    db: &PgPool,
    channel: Uuid,
    thread: Option<Uuid>,
    author: Uuid,
    body: &str,
    files: &[Uuid],
) -> sqlx::Result<Result<ChannelMessage, NotSent>> {
    let mut tx = db.begin().await?;
    let written = match write(&mut tx, channel, thread, author, body, files).await? {
        Ok(written) => written,
        Err(not_sent) => return Ok(Err(not_sent)),
    };
    tx.commit().await?;
    Ok(Ok(written.complete(db).await?))
}

/// A message `write` sent, to read whole (`complete`) once its transaction
/// is committed.
pub(super) struct Written(Row);

impl Written {
    pub(super) fn id(&self) -> Uuid {
        self.0.id
    }

    /// The message, with its files, reactions and replies.
    pub(super) async fn complete(self, db: &PgPool) -> sqlx::Result<ChannelMessage> {
        complete(db, vec![self.0]).await?.pop().ok_or(sqlx::Error::RowNotFound)
    }
}

/// `send_in`'s writes, in the caller's transaction: nothing is sent unless
/// it commits, and on `NotSent` it should roll back.
pub(super) async fn write(
    tx: &mut sqlx::PgConnection,
    channel: Uuid,
    thread: Option<Uuid>,
    author: Uuid,
    body: &str,
    files: &[Uuid],
) -> sqlx::Result<Result<Written, NotSent>> {
    let id = sqlx::query_scalar!(
        "INSERT INTO channel_messages (channel_id, author_id, body, thread_id)
         SELECT $1, $2, $3, $4
         WHERE $4::uuid IS NULL
            OR EXISTS (SELECT 1 FROM channel_messages t WHERE t.id = $4 AND t.channel_id = $1 AND t.thread_id IS NULL)
         RETURNING id",
        channel,
        author,
        body,
        thread,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        return Ok(Err(NotSent::Thread));
    };
    if !files.is_empty() {
        let attached = super::channel_files::attach(tx, channel, id, author, files).await?;
        if attached != files.len() as u64 {
            return Ok(Err(NotSent::Files));
        }
    }
    super::link_sites::add(&mut *tx, &ChannelMessage::link_domains(body)).await?;
    mention(tx, channel, id, author, body).await?;
    // Sent: not typing any more.
    sqlx::query!("DELETE FROM channel_typing WHERE channel_id = $1 AND user_id = $2", channel, author)
        .execute(&mut *tx)
        .await?;
    if let Some(thread) = thread {
        follow(tx, channel, thread, id, author).await?;
        mark_thread_read_in(tx, thread, author).await?;
    } else {
        // Writing in the channel is reading it.
        mark_read_in(tx, channel, author).await?;
    }
    // In a direct chat, writing is wanting it: a reply accepts a request,
    // and messaging someone again undoes declining theirs.
    sqlx::query!(
        "UPDATE channel_members m SET accepted_at = COALESCE(m.accepted_at, now()), declined_at = NULL
         FROM board_channels c
         WHERE c.id = m.channel_id AND c.board_id IS NULL AND m.channel_id = $1 AND m.user_id = $2
           AND (m.accepted_at IS NULL OR m.declined_at IS NOT NULL)",
        channel,
        author,
    )
    .execute(&mut *tx)
    .await?;
    // Read before committing, so it's there to read even if it's deleted
    // straight after.
    let row = sqlx::query_as!(
        Row,
        r#"SELECT m.id, m.channel_id, m.thread_id, m.body, m.created_at, m.edited_at, m.deleted_at,
                  m.pinned_at, m.pinned_by,
                  u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.id = $1"#,
        id,
    )
    .fetch_one(&mut *tx)
    .await?;
    Ok(Ok(Written(row)))
}

/// Tells those in `thread` (who started it, replied, or were mentioned in
/// it) of `reply`: a `channel_mentions` row of kind 'reply' each, but its
/// author's, and theirs if they were mentioned in it already. Only those
/// who still see the channel (`chat_sees`).
async fn follow(
    tx: &mut sqlx::PgConnection,
    channel: Uuid,
    thread: Uuid,
    reply: Uuid,
    author: Uuid,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO channel_mentions (message_id, user_id, kind)
         SELECT $1, f.user_id, 'reply'
         FROM (
             SELECT author_id AS user_id FROM channel_messages WHERE id = $2 OR thread_id = $2
             UNION
             SELECT mm.user_id FROM channel_mentions mm JOIN channel_messages x ON x.id = mm.message_id
             WHERE (x.id = $2 OR x.thread_id = $2) AND mm.kind = 'mention'
         ) f
         WHERE f.user_id <> $4 AND chat_sees($3, f.user_id)
         ON CONFLICT DO NOTHING",
        reply,
        thread,
        channel,
        author,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Notes that `user` has read `thread` up to now: its replies leave their
/// inbox. As with `mark_read`, only a reply since moves it.
pub async fn mark_thread_read(db: &PgPool, thread: Uuid, user: Uuid) -> sqlx::Result<()> {
    let mut conn = db.acquire().await?;
    mark_thread_read_in(&mut conn, thread, user).await
}

async fn mark_thread_read_in(conn: &mut sqlx::PgConnection, thread: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO thread_reads (user_id, thread_id) VALUES ($1, $2)
         ON CONFLICT (user_id, thread_id) DO UPDATE SET read_at = now()
         WHERE EXISTS (
             SELECT 1 FROM channel_messages r WHERE r.thread_id = $2 AND r.created_at > thread_reads.read_at
         )",
        user,
        thread,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Notes who `body` @mentions (`ChannelMessage::mentioned`): those who see
/// `channel` (`chat_sees`), but `author`. Their inboxes and devices hear of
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
         SELECT $1, u.id FROM users u
         WHERE lower(u.username) = ANY($3) AND u.id <> $4 AND chat_sees($2, u.id)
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
/// False if there's no such message of theirs, or it would be left empty,
/// or it was deleted. Sites it links to are saved for their icons, as
/// `send` does.
pub async fn edit_message(db: &PgPool, channel: Uuid, id: Uuid, author: Uuid, body: &str) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let edited = sqlx::query!(
        "UPDATE channel_messages m SET body = $4, edited_at = now()
         WHERE m.channel_id = $1 AND m.id = $2 AND m.author_id = $3 AND m.deleted_at IS NULL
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

/// Deletes a message of `author`'s in `channel`. One with replies is only
/// emptied (its text, files, reactions and mentions go), so its thread
/// stays; it goes with its last reply. False if there's no such message of
/// theirs.
pub async fn delete_message(db: &PgPool, channel: Uuid, id: Uuid, author: Uuid) -> sqlx::Result<bool> {
    delete_where(db, id, Some((channel, author))).await
}

/// Deletes any message, whoever wrote it, as `delete_message` does: a
/// moderator taking down reported content. False if it's already gone.
pub async fn remove(db: impl Acquire<'_, Database = Postgres>, id: Uuid) -> sqlx::Result<bool> {
    delete_where(db, id, None).await
}

/// Deletes message `id`; with `by`, only if it's in that channel and by
/// that author.
async fn delete_where(
    db: impl Acquire<'_, Database = Postgres>,
    id: Uuid,
    by: Option<(Uuid, Uuid)>,
) -> sqlx::Result<bool> {
    let (channel, author) = by.unzip();
    let mut tx = db.begin().await?;
    let found = sqlx::query!(
        r#"SELECT m.thread_id,
                  EXISTS (SELECT 1 FROM channel_messages r WHERE r.thread_id = m.id) AS "has_replies!"
           FROM channel_messages m
           WHERE m.id = $1 AND m.deleted_at IS NULL
             AND ($2::uuid IS NULL OR (m.channel_id = $2 AND m.author_id = $3))
           FOR UPDATE"#,
        id,
        channel,
        author,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(found) = found else {
        return Ok(false);
    };
    if found.has_replies {
        sqlx::query!(
            "UPDATE channel_messages SET body = '', edited_at = NULL, deleted_at = now(), pinned_at = NULL, pinned_by = NULL
             WHERE id = $1",
            id,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM channel_files WHERE message_id = $1", id).execute(&mut *tx).await?;
        sqlx::query!("DELETE FROM channel_reactions WHERE message_id = $1", id).execute(&mut *tx).await?;
        sqlx::query!("DELETE FROM channel_mentions WHERE message_id = $1", id).execute(&mut *tx).await?;
    } else {
        sqlx::query!("DELETE FROM channel_messages WHERE id = $1", id).execute(&mut *tx).await?;
        if let Some(root) = found.thread_id {
            sqlx::query!(
                "DELETE FROM channel_messages t
                 WHERE t.id = $1 AND t.deleted_at IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM channel_messages r WHERE r.thread_id = t.id)",
                root,
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

/// The channel's pinned messages, the last pinned first.
pub async fn pinned(db: &PgPool, channel: Uuid) -> sqlx::Result<Vec<ChannelMessage>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT m.id, m.channel_id, m.thread_id, m.body, m.created_at, m.edited_at, m.deleted_at,
                  m.pinned_at, m.pinned_by, u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.channel_id = $1 AND m.pinned_at IS NOT NULL
           ORDER BY m.pinned_at DESC, m.id
           LIMIT $2"#,
        channel,
        MAX_PINS,
    )
    .fetch_all(db)
    .await?;
    complete(db, rows).await
}

/// Up to `limit` of its messages, thread replies too, that match `text`,
/// newest first: by its words, as a search engine matches them
/// ("designs" finds "design"), or anywhere in a message, as typed (part of
/// a name, "api/v2"). Over one channel's messages, which its page index
/// narrows to, so no index of its own.
pub async fn search(db: &PgPool, channel: Uuid, text: &str, limit: i64) -> sqlx::Result<Vec<ChannelMessage>> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT m.id, m.channel_id, m.thread_id, m.body, m.created_at, m.edited_at, m.deleted_at,
                  m.pinned_at, m.pinned_by, u.id AS user_id, u.username, u.avatar_url, u.is_app
           FROM channel_messages m JOIN users u ON u.id = m.author_id
           WHERE m.channel_id = $1 AND m.deleted_at IS NULL
             AND (to_tsvector('english', m.body) @@ websearch_to_tsquery('english', $2)
                  OR m.body ILIKE '%' || replace(replace(replace($2, '\', '\\'), '%', '\%'), '_', '\_') || '%')
           ORDER BY m.created_at DESC, m.id DESC
           LIMIT $3"#,
        channel,
        text,
        limit,
    )
    .fetch_all(db)
    .await?;
    complete(db, rows).await
}

/// What came of `pin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pinned {
    /// Pinned or unpinned (or it was already).
    Done,
    /// No such message in the channel, or it was deleted.
    Missing,
    /// The channel has `MAX_PINS` already.
    Full,
}

/// Pins `message` in `channel` for `user` (`on`), or unpins it.
pub async fn pin(db: &PgPool, channel: Uuid, message: Uuid, user: Uuid, on: bool) -> sqlx::Result<Pinned> {
    let mut tx = db.begin().await?;
    // One pin at a time per channel, so two can't both take the last place.
    sqlx::query!("SELECT id FROM board_channels WHERE id = $1 FOR UPDATE", channel).fetch_optional(&mut *tx).await?;
    let found = sqlx::query!(
        r#"SELECT m.pinned_at IS NOT NULL AS "pinned!",
                  (SELECT count(*) FROM channel_messages p WHERE p.channel_id = $1 AND p.pinned_at IS NOT NULL) AS "pins!"
           FROM channel_messages m WHERE m.channel_id = $1 AND m.id = $2 AND m.deleted_at IS NULL"#,
        channel,
        message,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(found) = found else {
        return Ok(Pinned::Missing);
    };
    if found.pinned == on {
        return Ok(Pinned::Done);
    }
    if on && found.pins >= MAX_PINS {
        return Ok(Pinned::Full);
    }
    sqlx::query!(
        "UPDATE channel_messages
         SET pinned_at = CASE WHEN $3 THEN now() END, pinned_by = CASE WHEN $3 THEN $4::uuid END
         WHERE id = $1 AND channel_id = $2",
        message,
        channel,
        on,
        user,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Pinned::Done)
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
        r#"WITH m AS (SELECT id FROM channel_messages WHERE id = $2 AND channel_id = $1 AND deleted_at IS NULL),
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
/// by when they joined, as `me` sees them: with which app or tab of theirs
/// is in on their own row only.
pub async fn voice_members(db: &PgPool, board: Uuid, me: Uuid) -> sqlx::Result<Vec<VoiceMember>> {
    let rows = sqlx::query!(
        r#"SELECT p.channel_id, p.muted, p.joined_at, p.device, u.id, u.username, u.avatar_url,
                  CASE WHEN p.user_id = $3 THEN p.session END AS session
           FROM voice_presence p
           JOIN board_channels c ON c.id = p.channel_id
           JOIN users u ON u.id = p.user_id
           WHERE c.board_id = $1 AND p.seen_at > now() - make_interval(secs => $2)
           ORDER BY p.joined_at, u.id"#,
        board,
        VOICE_TIMEOUT_SECS as f64,
        me,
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
            device: row.device,
            session: row.session,
        })
        .collect())
}

/// How joining a voice channel went.
#[derive(Debug, PartialEq)]
pub enum VoiceJoin {
    /// In, from `device`; `left` is the channel they were in before, if it
    /// was another one (to take them out of its call).
    Joined { left: Option<Uuid> },
    /// `MAX_IN_CALL` others are in it already; nothing changed.
    Full,
}

/// Puts `user` in a voice channel from `device`, taking them out of any
/// other (one at a time, on any board) and from any other device. Callers
/// check it's a voice channel, and the device's label.
pub async fn join_voice(db: &PgPool, channel: Uuid, user: Uuid, device: &VoiceDevice) -> sqlx::Result<VoiceJoin> {
    let mut tx = db.begin().await?;
    // Joins at once wait for each other, so two can't both take the last
    // place.
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))", channel.to_string())
        .execute(&mut *tx)
        .await?;
    let before = sqlx::query_scalar!(
        "SELECT channel_id FROM voice_presence
         WHERE user_id = $1 AND seen_at > now() - make_interval(secs => $2)",
        user,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let others = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM voice_presence
           WHERE channel_id = $1 AND user_id <> $2 AND seen_at > now() - make_interval(secs => $3)"#,
        channel,
        user,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_one(&mut *tx)
    .await?;
    if others >= MAX_IN_CALL as i64 {
        return Ok(VoiceJoin::Full);
    }
    // Still in this one from another device: that's moving it here, so
    // it's not joining again.
    let staying = before == Some(channel);
    sqlx::query!(
        "INSERT INTO voice_presence (user_id, channel_id, session, device)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id) DO UPDATE
         SET channel_id = EXCLUDED.channel_id, session = EXCLUDED.session, device = EXCLUDED.device,
             muted = false, seen_at = now(),
             joined_at = CASE WHEN $5 THEN voice_presence.joined_at ELSE now() END",
        user,
        channel,
        device.session,
        device.label,
        staying,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(VoiceJoin::Joined { left: before.filter(|&before| before != channel) })
}

/// Whether `user` is in `channel` from `session`, as far as the board can
/// see (checked in lately).
pub async fn in_voice(db: &PgPool, channel: Uuid, user: Uuid, session: Uuid) -> sqlx::Result<bool> {
    let row = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM voice_presence
               WHERE user_id = $1 AND channel_id = $2 AND session = $3
                 AND seen_at > now() - make_interval(secs => $4)
           ) AS "in!""#,
        user,
        channel,
        session,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_one(db)
    .await?;
    Ok(row)
}

/// `session` checking in while it's in `channel`, with whether it's muted.
/// False if it isn't in it any more (joined another channel, or from
/// another device), so it can let go too.
pub async fn voice_heartbeat(db: &PgPool, channel: Uuid, user: Uuid, session: Uuid, muted: bool) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE voice_presence SET seen_at = now(), muted = $4
         WHERE user_id = $1 AND channel_id = $2 AND session = $3",
        user,
        channel,
        session,
        muted,
    )
    .one(db)
    .await
}

/// Takes `user` out of `channel`, if `session` is the one in it: a leave
/// that lands after they've joined another channel, or from another
/// device, mustn't drop them from that. Whether it did.
pub async fn leave_voice(db: &PgPool, channel: Uuid, user: Uuid, session: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM voice_presence WHERE user_id = $1 AND channel_id = $2 AND session = $3",
        user,
        channel,
        session,
    )
    .one(db)
    .await
}

/// Who's in each of `channels`, as the board sees it (checked in lately):
/// who may stay in their rooms (`jobs::voice_rooms`).
pub async fn voice_present(db: &PgPool, channels: &[Uuid]) -> sqlx::Result<HashMap<Uuid, Vec<Uuid>>> {
    let rows = sqlx::query!(
        "SELECT channel_id, user_id FROM voice_presence
         WHERE channel_id = ANY($1) AND seen_at > now() - make_interval(secs => $2)",
        channels,
        VOICE_TIMEOUT_SECS as f64,
    )
    .fetch_all(db)
    .await?;
    let mut present: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for row in rows {
        present.entry(row.channel_id).or_default().push(row.user_id);
    }
    Ok(present)
}

/// Takes `user` out of any of the board's voice channels, when they're
/// taken off it: the channel they were in, if any, to end their call.
pub async fn leave_board_voice(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "DELETE FROM voice_presence p USING board_channels c
         WHERE p.user_id = $2 AND c.id = p.channel_id AND c.board_id = $1
         RETURNING p.channel_id",
        board,
        user,
    )
    .fetch_optional(db)
    .await
}

/// When `user` last read `channel`, if ever: where the channel's "New"
/// line goes.
pub async fn read_at(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<Option<DateTime<Utc>>> {
    sqlx::query_scalar!("SELECT read_at FROM channel_reads WHERE channel_id = $1 AND user_id = $2", channel, user)
        .fetch_optional(db)
        .await
}

/// Notes that `user` is typing in `channel`. Within a couple of seconds of
/// the last time, it's left be, so pinging often doesn't wake everyone.
pub async fn typing(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO channel_typing (channel_id, user_id) VALUES ($1, $2)
         ON CONFLICT (channel_id, user_id) DO UPDATE SET at = now()
         WHERE channel_typing.at < now() - make_interval(secs => 2)",
        channel,
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Who's typing in `channel` (in the last `TYPING_SECS`) but `me`, longest
/// first.
pub async fn typing_now(db: &PgPool, channel: Uuid, me: Uuid) -> sqlx::Result<Vec<Uuid>> {
    sqlx::query_scalar!(
        "SELECT user_id FROM channel_typing
         WHERE channel_id = $1 AND user_id <> $2 AND at > now() - make_interval(secs => $3)
         ORDER BY at, user_id",
        channel,
        me,
        TYPING_SECS as f64,
    )
    .fetch_all(db)
    .await
}

/// Notes that `user` has read `channel` up to now, for the inbox's busy
/// channels (`db::inbox::busy_channels`). Once they have, only a message
/// since moves it: unread counts compare messages' times with it, and
/// leaving it be when nothing came keeps its trigger (the inbox's notice,
/// and every badge refetch it sets off) quiet.
pub async fn mark_read(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<()> {
    let mut conn = db.acquire().await?;
    mark_read_in(&mut conn, channel, user).await
}

async fn mark_read_in(conn: &mut sqlx::PgConnection, channel: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO channel_reads (user_id, channel_id) VALUES ($1, $2)
         ON CONFLICT (user_id, channel_id) DO UPDATE SET read_at = now()
         WHERE EXISTS (
             SELECT 1 FROM channel_messages m WHERE m.channel_id = $2 AND m.created_at > channel_reads.read_at
         )",
        user,
        channel,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// `read_at`, then `mark_read`, in one statement: when they'd last read it
/// before now.
async fn read_and_mark(db: &PgPool, channel: Uuid, user: Uuid) -> sqlx::Result<Option<DateTime<Utc>>> {
    // Every part of the statement sees the table as it was before it:
    // `before` is the last read, not this one.
    sqlx::query_scalar!(
        r#"WITH before AS (SELECT read_at FROM channel_reads WHERE user_id = $1 AND channel_id = $2),
                marked AS (
                    INSERT INTO channel_reads (user_id, channel_id) VALUES ($1, $2)
                    ON CONFLICT (user_id, channel_id) DO UPDATE SET read_at = now()
                    WHERE EXISTS (
                        SELECT 1 FROM channel_messages m
                        WHERE m.channel_id = $2 AND m.created_at > channel_reads.read_at
                    )
                )
           SELECT (SELECT read_at FROM before) AS "read_at?""#,
        user,
        channel,
    )
    .fetch_one(db)
    .await
}
