//! The inbox (`models::inbox`): notices, stored as things happen, and busy
//! channels, worked out from `channel_reads` when the inbox is read.

use sqlx::{PgExecutor, PgPool, types::Uuid};

use models::{
    conversation::InboxCounts,
    inbox::{BusyChannel, InboxFeed, MENTION_DAYS, MeetingNotice, Mention, Notice, NoticeKind},
    user::PublicUser,
};

/// Tells each of `users` that `actor` did `kind` on `board` (adding
/// `work_item`, for `NoticeKind::WorkItem`).
pub async fn notify(
    db: impl PgExecutor<'_>,
    users: &[Uuid],
    kind: NoticeKind,
    board: Uuid,
    actor: Uuid,
    work_item: Option<Uuid>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id, work_item_id)
         SELECT unnest($1::uuid[]), $2, $3, $4, $5",
        users,
        kind.slug(),
        board,
        actor,
        work_item,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Tells the board's owner.
pub async fn notify_owner(db: impl PgExecutor<'_>, board: Uuid, kind: NoticeKind, actor: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id)
         SELECT owner_id, $2, id, $3 FROM boards WHERE id = $1 AND owner_id <> $3",
        board,
        kind.slug(),
        actor,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Tells the board's managers: whoever's role lets people in
/// (`Permission::Invite`), the owner always.
pub async fn notify_managers(db: impl PgExecutor<'_>, board: Uuid, kind: NoticeKind, actor: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id)
         SELECT user_id, $2, board_id, $3 FROM board_members
         WHERE board_id = $1 AND joined_at IS NOT NULL AND user_id <> $3
           AND 'members.invite' = ANY (board_member_permissions(board_id, user_id))",
        board,
        kind.slug(),
        actor,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Tells everyone on the board but `actor`; for a work item on a
/// members-only todo board, its other members; on a private one, nobody.
/// Written in the transaction that made the item, so it's told of only if
/// it's there.
pub async fn notify_members(
    db: impl PgExecutor<'_>,
    board: Uuid,
    kind: NoticeKind,
    actor: Uuid,
    work_item: Option<Uuid>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO notifications (user_id, kind, board_id, actor_id, work_item_id)
         SELECT m.user_id, $2, m.board_id, $3, $4 FROM board_members m
         WHERE m.board_id = $1 AND m.joined_at IS NOT NULL AND m.user_id <> $3
           AND NOT EXISTS (SELECT 1 FROM work_items w JOIN spaces s ON s.id = w.space_id
                           WHERE w.id = $4
                             AND (s.private_to IS NOT NULL
                                  OR NOT space_visible(s.id, s.private_to, s.members_only, m.user_id)))",
        board,
        kind.slug(),
        actor,
        work_item,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Drops the owner's notice of `actor`'s request to join, once it's taken
/// back.
pub async fn forget_request(db: impl PgExecutor<'_>, board: Uuid, actor: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM notifications WHERE board_id = $1 AND actor_id = $2 AND kind = 'join_request'",
        board,
        actor,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// `user`'s notices, newest first, leaving out those about people either
/// side has blocked since, and those about work items they can't see now
/// (gone private to someone else, or members only without them).
pub async fn notices(db: &PgPool, user: Uuid, limit: i64) -> sqlx::Result<Vec<Notice>> {
    let rows = sqlx::query!(
        r#"SELECT n.id, n.kind AS "kind: NoticeKind", n.board_id, b.name AS board_name, n.created_at, n.read_at,
                  a.id AS "a_id?", a.username AS "a_username?", a.avatar_url AS a_avatar_url,
                  w.number AS "w_number?", w.title AS "w_title?",
                  mt.title AS "mt_title?", n.occurs_at, mt.channel_id AS mt_channel_id,
                  CASE n.kind
                      WHEN 'join_request' THEN EXISTS (
                          SELECT 1 FROM board_members m
                          WHERE m.board_id = n.board_id AND m.user_id = n.actor_id
                            AND m.joined_at IS NULL AND m.declined_at IS NULL)
                      WHEN 'board_invite' THEN EXISTS (
                          SELECT 1 FROM board_invites i WHERE i.board_id = n.board_id AND i.user_id = n.user_id)
                      ELSE false
                  END AS "pending!"
           FROM notifications n
           JOIN boards b ON b.id = n.board_id
           LEFT JOIN users a ON a.id = n.actor_id
           LEFT JOIN work_items w ON w.id = n.work_item_id
           LEFT JOIN board_meetings mt ON mt.id = n.meeting_id
           WHERE n.user_id = $1 AND n.kind <> 'work_item_comment'
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $1 AND ub.blocked_id = n.actor_id)
                    OR (ub.blocker_id = n.actor_id AND ub.blocked_id = $1))
             AND NOT EXISTS (
                 SELECT 1 FROM spaces ws
                 WHERE ws.id = w.space_id AND NOT space_visible(ws.id, ws.private_to, ws.members_only, $1))
           ORDER BY n.created_at DESC, n.id
           LIMIT $2"#,
        user,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Notice {
            id: row.id,
            kind: row.kind,
            board_id: row.board_id,
            board_name: row.board_name,
            actor: PublicUser::maybe(row.a_id, row.a_username, row.a_avatar_url),
            work_item: row.w_number.zip(row.w_title),
            meeting: row.mt_title.zip(row.occurs_at).map(|(title, occurs_at)| MeetingNotice {
                title,
                occurs_at,
                channel_id: row.mt_channel_id,
            }),
            comment: None,
            created_at: row.created_at,
            read: row.read_at.is_some(),
            pending: row.pending,
        })
        .collect())
}

/// Text channels and chats on `user`'s boards that they see and hear all of
/// (their level there is `NotifyLevel::All`, the default), with messages
/// from others since they last read them (or joined the board), most first.
/// A chat without a name is "a chat".
pub async fn busy_channels(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<BusyChannel>> {
    sqlx::query_as!(
        BusyChannel,
        r#"SELECT b.id AS board_id, b.name AS board_name, c.id AS channel_id,
                  CASE WHEN c.name = '' THEN 'a chat' ELSE c.name END AS "channel_name!",
                  count(msg.id) AS "unread!", max(msg.created_at) AS "latest_at!"
           FROM board_members m
           JOIN boards b ON b.id = m.board_id
           JOIN board_channels c ON c.board_id = m.board_id AND c.kind = 'text'
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = m.user_id
           JOIN channel_messages msg ON msg.channel_id = c.id AND msg.thread_id IS NULL
                AND msg.author_id <> m.user_id
                AND msg.created_at > COALESCE(r.read_at, m.joined_at)
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL AND channel_visible(c.id, c.members_only, m.user_id)
             AND chat_notify_level(m.user_id, c.id) = 'all'
           GROUP BY b.id, b.name, c.id, c.name
           ORDER BY count(msg.id) DESC, c.id"#,
        user,
    )
    .fetch_all(db)
    .await
}

/// How many `busy_channels` `user` has with a message since they last
/// opened the inbox (`inbox_reads`), without listing them: for the dot,
/// which opening the inbox clears.
pub async fn busy_count(db: &PgPool, user: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
           FROM board_members m
           JOIN board_channels c ON c.board_id = m.board_id AND c.kind = 'text'
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = m.user_id
           LEFT JOIN inbox_reads ir ON ir.user_id = m.user_id
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL AND channel_visible(c.id, c.members_only, m.user_id)
             AND chat_notify_level(m.user_id, c.id) = 'all'
             AND EXISTS (
                 SELECT 1 FROM channel_messages msg
                 WHERE msg.channel_id = c.id AND msg.thread_id IS NULL AND msg.author_id <> m.user_id
                   AND msg.created_at > COALESCE(r.read_at, m.joined_at)
                   AND msg.created_at > COALESCE(ir.read_at, '-infinity'))"#,
        user,
    )
    .fetch_one(db)
    .await
}

/// What `user`'s inbox shows: their newest `limit` notices, channels with
/// unread messages, and recent mentions.
pub async fn feed(db: &PgPool, user: Uuid, limit: i64) -> sqlx::Result<InboxFeed> {
    let (notices, channels, mentions, comments) = tokio::try_join!(
        notices(db, user, limit),
        busy_channels(db, user),
        mentions(db, user, limit),
        comment_notices(db, user, limit),
    )?;
    Ok(InboxFeed { notices, channels, mentions, comments })
}

/// `user`'s notices of comments on work items (`NoticeKind::WorkItemComment`),
/// newest first, leaving out those by people either side has blocked since
/// and those on items they can't see now.
pub async fn comment_notices(db: &PgPool, user: Uuid, limit: i64) -> sqlx::Result<Vec<Notice>> {
    let rows = sqlx::query!(
        r#"SELECT n.id, n.board_id, b.name AS board_name, n.created_at, n.read_at,
                  a.id AS "a_id?", a.username AS "a_username?", a.avatar_url AS a_avatar_url,
                  w.number, w.title, k.body
           FROM notifications n
           JOIN boards b ON b.id = n.board_id
           JOIN work_items w ON w.id = n.work_item_id
           JOIN spaces ws ON ws.id = w.space_id
           JOIN work_item_comments k ON k.id = n.comment_id
           LEFT JOIN users a ON a.id = n.actor_id
           WHERE n.user_id = $1 AND n.kind = 'work_item_comment'
             AND space_visible(ws.id, ws.private_to, ws.members_only, $1)
             AND NOT EXISTS (
                 SELECT 1 FROM user_blocks ub
                 WHERE (ub.blocker_id = $1 AND ub.blocked_id = n.actor_id)
                    OR (ub.blocker_id = n.actor_id AND ub.blocked_id = $1))
           ORDER BY n.created_at DESC, n.id
           LIMIT $2"#,
        user,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Notice {
            id: row.id,
            kind: NoticeKind::WorkItemComment,
            board_id: row.board_id,
            board_name: row.board_name,
            actor: PublicUser::maybe(row.a_id, row.a_username, row.a_avatar_url),
            work_item: Some((row.number, row.title)),
            meeting: None,
            comment: Some(row.body),
            created_at: row.created_at,
            read: row.read_at.is_some(),
            pending: false,
        })
        .collect())
}

/// Where `user` was @mentioned, or replied to in a thread they're in, in
/// the last `MENTION_DAYS`, newest first, at most `limit`: in channels and
/// chats they still see, and hear more than nothing from. One outside a
/// thread is read once they've read the channel past it; one in a thread,
/// once they've opened the thread since.
pub async fn mentions(db: &PgPool, user: Uuid, limit: i64) -> sqlx::Result<Vec<Mention>> {
    let rows = sqlx::query!(
        r#"SELECT mm.message_id, b.id AS board_id, b.name AS board_name, c.id AS channel_id, c.name AS channel_name,
                  c.is_chat, a.id AS author_id, a.username, a.avatar_url, m.body, m.created_at,
                  m.thread_id, mm.kind = 'reply' AS "reply!",
                  COALESCE(CASE WHEN m.thread_id IS NULL THEN r.read_at ELSE tr.read_at END >= m.created_at, false)
                      AS "read!"
           FROM channel_mentions mm
           JOIN channel_messages m ON m.id = mm.message_id
           JOIN users a ON a.id = m.author_id
           JOIN board_channels c ON c.id = m.channel_id
           JOIN boards b ON b.id = c.board_id
           JOIN board_members bm ON bm.board_id = c.board_id AND bm.user_id = mm.user_id AND bm.joined_at IS NOT NULL
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = mm.user_id
           LEFT JOIN thread_reads tr ON tr.thread_id = m.thread_id AND tr.user_id = mm.user_id
           WHERE mm.user_id = $1 AND mm.created_at > now() - make_interval(days => $2)
             AND channel_visible(c.id, c.members_only, mm.user_id)
             AND chat_notify_level(mm.user_id, c.id) <> 'nothing'
           ORDER BY mm.created_at DESC, mm.message_id
           LIMIT $3"#,
        user,
        MENTION_DAYS,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Mention {
            message_id: row.message_id,
            board_id: row.board_id,
            board_name: row.board_name,
            channel_id: row.channel_id,
            channel_name: row.channel_name,
            is_chat: row.is_chat,
            author: PublicUser::new(row.author_id, row.username, row.avatar_url),
            body: row.body,
            created_at: row.created_at,
            read: row.read,
            thread_id: row.thread_id,
            reply: row.reply,
        })
        .collect())
}

/// Everything waiting for `user`, as the top bar's dots count it: unread
/// direct chats, message and friend requests, and for the inbox, unread
/// notices, and busy channels and mentions with something new since the
/// inbox was last opened (it's seen there, though not yet read). Its total is the app icon's badge
/// (`push`).
pub async fn counts(db: &PgPool, user: Uuid) -> sqlx::Result<InboxCounts> {
    let (mut counts, friend_requests, notices, channels, mentions) = tokio::try_join!(
        super::direct::counts(db, user),
        super::friends::incoming_count(db, user),
        unread(db, user),
        busy_count(db, user),
        unread_mentions(db, user),
    )?;
    counts.friend_requests = friend_requests;
    counts.inbox = notices + channels + mentions;
    Ok(counts)
}

/// `user`'s unread mentions and replies in threads since they last opened
/// the inbox, but those that make a channel unread (a mention outside a
/// thread, in a channel they hear all of), which are counted with it.
async fn unread_mentions(db: &PgPool, user: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
           FROM channel_mentions mm
           JOIN channel_messages m ON m.id = mm.message_id
           JOIN board_channels c ON c.id = m.channel_id
           JOIN board_members bm ON bm.board_id = c.board_id AND bm.user_id = mm.user_id AND bm.joined_at IS NOT NULL
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = mm.user_id
           LEFT JOIN thread_reads tr ON tr.thread_id = m.thread_id AND tr.user_id = mm.user_id
           WHERE mm.user_id = $1 AND mm.created_at > now() - make_interval(days => $2)
             AND channel_visible(c.id, c.members_only, mm.user_id)
             AND (m.thread_id IS NOT NULL OR chat_notify_level(mm.user_id, c.id) = 'mentions')
             AND chat_notify_level(mm.user_id, c.id) <> 'nothing'
             AND NOT COALESCE(CASE WHEN m.thread_id IS NULL THEN r.read_at ELSE tr.read_at END >= m.created_at, false)
             AND m.created_at > COALESCE((SELECT read_at FROM inbox_reads WHERE user_id = $1), '-infinity')"#,
        user,
        MENTION_DAYS,
    )
    .fetch_one(db)
    .await
}

/// How many unread notices `user` has.
pub async fn unread(db: &PgPool, user: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM notifications WHERE user_id = $1 AND read_at IS NULL"#,
        user,
    )
    .fetch_one(db)
    .await
}

/// `user` opened the inbox: marks all their notices read, and notes when,
/// so the dot leaves out busy channels and mentions seen there
/// (`busy_count`, `unread_mentions`). One statement, so both or neither.
pub async fn mark_read(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "WITH seen AS (
             INSERT INTO inbox_reads (user_id, read_at) VALUES ($1, now())
             ON CONFLICT (user_id) DO UPDATE SET read_at = EXCLUDED.read_at
         )
         UPDATE notifications SET read_at = now() WHERE user_id = $1 AND read_at IS NULL",
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}
