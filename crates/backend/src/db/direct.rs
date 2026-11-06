//! Direct messages: chats between two people on no board (see
//! `migrations/*_off_board_chats.sql`). Their messages, files, reactions,
//! threads and pins are a channel's (`db::channels`); what's here is only
//! what's theirs: finding or opening the chat for a pair, and the message
//! request. Who sees a chat in which folder (`Folder`) depends on each
//! member's `accepted_at` and on whether the two are friends, so it's
//! worked out per query rather than stored.

use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool, types::Uuid};

use models::{
    conversation::{ConversationSummary, Folder, InboxCounts, Message},
    user::PublicUser,
};
use super::Affects;

/// `board_channels.direct_key` for the pair: "<lower id>:<higher id>".
fn direct_key(a: Uuid, b: Uuid) -> String {
    if a < b { format!("{a}:{b}") } else { format!("{b}:{a}") }
}

/// Finds the chat between `a` and `b`, making it if needed (as `a`'s).
/// Takes a connection so it can run inside a caller's transaction. `post`
/// is recorded only if the chat doesn't have one already. New members
/// haven't accepted it; see `accept_in`.
pub async fn find_or_create(conn: &mut PgConnection, a: Uuid, b: Uuid, post: Option<Uuid>) -> sqlx::Result<Uuid> {
    let key = direct_key(a, b);
    let id = sqlx::query_scalar!(
        "INSERT INTO board_channels (board_id, kind, name, members_only, is_chat, created_by, direct_key, post_id)
         VALUES (NULL, 'text', '', true, true, $1, $2, $3)
         ON CONFLICT (direct_key) DO UPDATE SET post_id = COALESCE(board_channels.post_id, EXCLUDED.post_id)
         RETURNING id",
        a,
        key,
        post,
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO channel_members (channel_id, user_id) VALUES ($1, $2), ($1, $3)
         ON CONFLICT DO NOTHING",
        id,
        a,
        b,
    )
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Opens a chat from `from` to `to`, or finds theirs, accepting it on
/// `from`'s side: starting one is wanting it. Callers check `to` exists.
pub async fn open(db: &PgPool, from: Uuid, to: Uuid) -> sqlx::Result<Uuid> {
    let mut tx = db.begin().await?;
    let id = find_or_create(&mut tx, from, to, None).await?;
    accept_in(&mut tx, id, from).await?;
    tx.commit().await?;
    Ok(id)
}

/// The chat between `me` and `other`, if there is one.
pub async fn with(db: &PgPool, me: Uuid, other: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "SELECT c.id FROM board_channels c
         JOIN channel_members m ON m.channel_id = c.id AND m.user_id = $1
         WHERE c.direct_key = $2",
        me,
        direct_key(me, other),
    )
    .fetch_optional(db)
    .await
}

/// Moves the chat into `user`'s Messages (undoing a decline). Takes a
/// connection to run inside a caller's transaction. False unless it's a
/// direct chat they're in.
pub async fn accept_in(conn: &mut PgConnection, chat: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE channel_members m SET accepted_at = COALESCE(m.accepted_at, now()), declined_at = NULL
         FROM board_channels c
         WHERE c.id = m.channel_id AND c.board_id IS NULL AND m.channel_id = $1 AND m.user_id = $2",
        chat,
        user,
    )
    .one(&mut *conn)
    .await
}

/// Accepts a message request. False if `user` isn't in the chat.
pub async fn accept(db: &PgPool, chat: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let mut conn = db.acquire().await?;
    accept_in(&mut conn, chat, user).await
}

/// Declines a message request: it leaves `user`'s lists, and its sender
/// still can't send more. False unless it's a request `user` hasn't
/// accepted.
pub async fn decline(db: &PgPool, chat: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE channel_members m SET declined_at = now()
         FROM board_channels c
         WHERE c.id = m.channel_id AND c.board_id IS NULL
           AND m.channel_id = $1 AND m.user_id = $2 AND m.accepted_at IS NULL",
        chat,
        user,
    )
    .one(db)
    .await
}

/// Where a direct chat stands for one of its members: what
/// `actions::Actor::chat` decides by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The other person.
    pub other: Uuid,
    pub friends: bool,
    pub accepted: bool,
    pub other_accepted: bool,
    /// They've blocked each other, either way.
    pub blocked: bool,
    /// This member has a message in it (not deleted).
    pub sent: bool,
}

impl Standing {
    /// Still a message request: one of them hasn't accepted it, and they
    /// aren't friends. Until it's accepted, all either can do is write
    /// (the sender their one message, which they may edit or take back;
    /// the other a reply, which accepts it) and read.
    pub fn is_request(&self) -> bool {
        !(self.friends || (self.accepted && self.other_accepted))
    }

    /// This member's own request, waiting: they can't send more until the
    /// other accepts it.
    pub fn request_pending(&self) -> bool {
        !self.friends && !self.other_accepted && self.sent
    }
}

/// Where direct chat `chat` stands for `user`; `None` unless it's a direct
/// chat they're in.
pub async fn standing(db: &PgPool, chat: Uuid, user: Uuid) -> sqlx::Result<Option<Standing>> {
    sqlx::query_as!(
        Standing,
        r#"SELECT o.user_id AS other,
                  (f.accepted_at IS NOT NULL) AS "friends!",
                  (me.accepted_at IS NOT NULL) AS "accepted!",
                  (o.accepted_at IS NOT NULL) AS "other_accepted!",
                  EXISTS (
                      SELECT 1 FROM user_blocks b
                      WHERE (b.blocker_id = me.user_id AND b.blocked_id = o.user_id)
                         OR (b.blocker_id = o.user_id AND b.blocked_id = me.user_id)
                  ) AS "blocked!",
                  EXISTS (
                      SELECT 1 FROM channel_messages m
                      WHERE m.channel_id = c.id AND m.author_id = me.user_id AND m.deleted_at IS NULL
                  ) AS "sent!"
           FROM board_channels c
           JOIN channel_members me ON me.channel_id = c.id AND me.user_id = $2
           JOIN channel_members o ON o.channel_id = c.id AND o.user_id <> me.user_id
           LEFT JOIN friendships f
               ON f.user_low = LEAST(me.user_id, o.user_id) AND f.user_high = GREATEST(me.user_id, o.user_id)
           WHERE c.id = $1 AND c.board_id IS NULL"#,
        chat,
        user,
    )
    .fetch_optional(db)
    .await
}

struct SummaryRow {
    id: Uuid,
    post_id: Option<Uuid>,
    last_message_at: DateTime<Utc>,
    other_id: Uuid,
    other_username: Option<String>,
    other_avatar_url: Option<String>,
    last_id: Option<Uuid>,
    last_sender_id: Option<Uuid>,
    last_body: Option<String>,
    last_created_at: Option<DateTime<Utc>>,
    unread_count: i64,
    in_messages: bool,
    friends: bool,
    request_pending: bool,
}

impl From<SummaryRow> for ConversationSummary {
    fn from(row: SummaryRow) -> Self {
        let last_message = match (row.last_id, row.last_sender_id, row.last_body, row.last_created_at) {
            (Some(id), Some(sender_id), Some(body), Some(created_at)) => Some(Message {
                id,
                conversation_id: row.id,
                sender_id,
                body,
                created_at,
            }),
            _ => None,
        };
        ConversationSummary {
            id: row.id,
            with: PublicUser::new(row.other_id, row.other_username, row.other_avatar_url),
            post_id: row.post_id,
            last_message,
            last_message_at: row.last_message_at,
            unread_count: row.unread_count,
            folder: if row.in_messages { Folder::Messages } else { Folder::Requests },
            friends: row.friends,
            request_pending: row.request_pending,
        }
    }
}

/// `user`'s chats, most recently active first, leaving out requests they
/// declined; just the one if `id` is given (and `user` is in it), declined
/// or not. A request whose sender took their message back is left out
/// either way, as if it were never sent. Messages are the chat's own (not
/// replies in threads); the last one's text is empty if it only had files.
async fn summaries(db: &PgPool, user: Uuid, id: Option<Uuid>) -> sqlx::Result<Vec<ConversationSummary>> {
    let rows = sqlx::query_as!(
        SummaryRow,
        r#"SELECT c.id, c.post_id, COALESCE(lm.created_at, c.created_at) AS "last_message_at!",
                  o.user_id AS other_id, ou.username AS other_username,
                  ou.avatar_url AS other_avatar_url,
                  lm.id AS "last_id?", lm.author_id AS "last_sender_id?",
                  lm.body AS "last_body?", lm.created_at AS "last_created_at?",
                  (SELECT count(*) FROM channel_messages m
                   WHERE m.channel_id = c.id AND m.thread_id IS NULL AND m.deleted_at IS NULL
                     AND m.author_id <> me.user_id
                     AND (r.read_at IS NULL OR m.created_at > r.read_at)) AS "unread_count!",
                  (me.accepted_at IS NOT NULL OR f.accepted_at IS NOT NULL) AS "in_messages!",
                  (f.accepted_at IS NOT NULL) AS "friends!",
                  (o.accepted_at IS NULL AND f.accepted_at IS NULL AND EXISTS (
                      SELECT 1 FROM channel_messages m
                      WHERE m.channel_id = c.id AND m.author_id = me.user_id AND m.deleted_at IS NULL
                  )) AS "request_pending!"
           FROM channel_members me
           JOIN board_channels c ON c.id = me.channel_id AND c.board_id IS NULL
           JOIN channel_members o ON o.channel_id = c.id AND o.user_id <> me.user_id
           JOIN users ou ON ou.id = o.user_id
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = me.user_id
           LEFT JOIN friendships f
               ON f.user_low = LEAST(me.user_id, o.user_id) AND f.user_high = GREATEST(me.user_id, o.user_id)
           LEFT JOIN LATERAL (
               SELECT m.id, m.author_id, m.body, m.created_at FROM channel_messages m
               WHERE m.channel_id = c.id AND m.thread_id IS NULL AND m.deleted_at IS NULL
               ORDER BY m.created_at DESC, m.id DESC LIMIT 1
           ) lm ON true
           WHERE me.user_id = $1
             AND ($2::uuid IS NULL OR c.id = $2)
             AND ($2::uuid IS NOT NULL OR me.declined_at IS NULL)
             AND (me.accepted_at IS NOT NULL OR f.accepted_at IS NOT NULL OR EXISTS (
                      SELECT 1 FROM channel_messages m
                      WHERE m.channel_id = c.id AND m.author_id = o.user_id AND m.deleted_at IS NULL
                  ))
           ORDER BY 3 DESC
           LIMIT 200"#,
        user,
        id,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(ConversationSummary::from).collect())
}

pub async fn list(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<ConversationSummary>> {
    summaries(db, user, None).await
}

/// None if it doesn't exist or `user` isn't in it.
pub async fn find(db: &PgPool, user: Uuid, id: Uuid) -> sqlx::Result<Option<ConversationSummary>> {
    Ok(summaries(db, user, Some(id)).await?.pop())
}

/// For the top bar: chats in `user`'s Messages with something unread, and
/// requests they haven't answered. (`friend_requests` is left for
/// `friends::incoming_count`.)
pub async fn counts(db: &PgPool, user: Uuid) -> sqlx::Result<InboxCounts> {
    let row = sqlx::query!(
        r#"SELECT count(*) FILTER (WHERE in_messages AND unread) AS "unread!",
                  count(*) FILTER (WHERE NOT in_messages AND from_them) AS "requests!"
           FROM (
               SELECT (me.accepted_at IS NOT NULL OR f.accepted_at IS NOT NULL) AS in_messages,
                      EXISTS (
                          SELECT 1 FROM channel_messages m
                          WHERE m.channel_id = me.channel_id AND m.thread_id IS NULL AND m.deleted_at IS NULL
                            AND m.author_id <> me.user_id
                            AND (r.read_at IS NULL OR m.created_at > r.read_at)
                      ) AS unread,
                      EXISTS (
                          SELECT 1 FROM channel_messages m
                          WHERE m.channel_id = me.channel_id AND m.author_id = o.user_id AND m.deleted_at IS NULL
                      ) AS from_them
               FROM channel_members me
               JOIN board_channels c ON c.id = me.channel_id AND c.board_id IS NULL
               JOIN channel_members o ON o.channel_id = me.channel_id AND o.user_id <> me.user_id
               LEFT JOIN channel_reads r ON r.channel_id = me.channel_id AND r.user_id = me.user_id
               LEFT JOIN friendships f
                   ON f.user_low = LEAST(me.user_id, o.user_id) AND f.user_high = GREATEST(me.user_id, o.user_id)
               WHERE me.user_id = $1 AND me.declined_at IS NULL
           ) mine"#,
        user,
    )
    .fetch_one(db)
    .await?;
    Ok(InboxCounts { unread: row.unread, requests: row.requests, ..Default::default() })
}

/// Takes `user` out of every direct chat, deleting the chats: the other
/// person isn't left with a chat missing half its messages. Run in the
/// transaction that deletes the user.
pub async fn delete_all_of(conn: &mut PgConnection, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM board_channels c
         WHERE c.board_id IS NULL
           AND EXISTS (SELECT 1 FROM channel_members m WHERE m.channel_id = c.id AND m.user_id = $1)",
        user,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
