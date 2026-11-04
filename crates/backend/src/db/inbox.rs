//! The inbox (`models::inbox`): notices, stored as things happen, and busy
//! channels, worked out from `channel_reads` when the inbox is read.

use sqlx::{PgExecutor, PgPool, types::Uuid};

use models::{
    conversation::InboxCounts,
    inbox::{BUSY_CHANNEL, BusyChannel, MeetingNotice, Notice, NoticeKind},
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
pub async fn notify_owner(db: &PgPool, board: Uuid, kind: NoticeKind, actor: Uuid) -> sqlx::Result<()> {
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
pub async fn notify_managers(db: &PgPool, board: Uuid, kind: NoticeKind, actor: Uuid) -> sqlx::Result<()> {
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
pub async fn notify_members(
    db: &PgPool,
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
pub async fn forget_request(db: &PgPool, board: Uuid, actor: Uuid) -> sqlx::Result<()> {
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
        r#"SELECT n.id, n.kind, n.board_id, b.name AS board_name, n.created_at, n.read_at,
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
           WHERE n.user_id = $1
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
        .filter_map(|row| {
            Some(Notice {
                id: row.id,
                // Only ever written from `NoticeKind`; the CHECK keeps it so.
                kind: NoticeKind::from_slug(&row.kind)?,
                board_id: row.board_id,
                board_name: row.board_name,
                actor: PublicUser::maybe(row.a_id, row.a_username, row.a_avatar_url),
                work_item: row.w_number.zip(row.w_title),
                meeting: row.mt_title.zip(row.occurs_at).map(|(title, occurs_at)| MeetingNotice {
                    title,
                    occurs_at,
                    channel_id: row.mt_channel_id,
                }),
                created_at: row.created_at,
                read: row.read_at.is_some(),
                pending: row.pending,
            })
        })
        .collect())
}

/// Text channels and chats on `user`'s boards that they see, with more than
/// `BUSY_CHANNEL` messages from others since they last read them (or
/// joined the board), most first. A chat without a name is "a chat".
pub async fn busy_channels(db: &PgPool, user: Uuid) -> sqlx::Result<Vec<BusyChannel>> {
    sqlx::query_as!(
        BusyChannel,
        r#"SELECT c.board_id, b.name AS board_name, c.id AS channel_id,
                  CASE WHEN c.name = '' THEN 'a chat' ELSE c.name END AS "channel_name!",
                  count(msg.id) AS "unread!", max(msg.created_at) AS "latest_at!"
           FROM board_members m
           JOIN boards b ON b.id = m.board_id
           JOIN board_channels c ON c.board_id = m.board_id AND c.kind = 'text'
           LEFT JOIN channel_reads r ON r.channel_id = c.id AND r.user_id = m.user_id
           JOIN channel_messages msg ON msg.channel_id = c.id
                AND msg.author_id <> m.user_id
                AND msg.created_at > COALESCE(r.read_at, m.joined_at)
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL AND channel_visible(c.id, c.members_only, m.user_id)
           GROUP BY c.board_id, b.name, c.id, c.name
           HAVING count(msg.id) > $2
           ORDER BY count(msg.id) DESC, c.id"#,
        user,
        BUSY_CHANNEL,
    )
    .fetch_all(db)
    .await
}

/// Everything waiting for `user`, as the top bar's dots count it: unread
/// conversations, message and friend requests, and for the inbox, unread
/// notices and busy channels. Its total is the app icon's badge
/// (`push`).
pub async fn counts(db: &PgPool, user: Uuid) -> sqlx::Result<InboxCounts> {
    let mut counts = super::conversations::counts(db, user).await?;
    counts.friend_requests = super::friends::incoming_count(db, user).await?;
    counts.inbox = unread(db, user).await? + busy_channels(db, user).await?.len() as i64;
    Ok(counts)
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

/// Marks all `user`'s notices read: they've opened the inbox.
pub async fn mark_read(db: &PgPool, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE notifications SET read_at = now() WHERE user_id = $1 AND read_at IS NULL", user)
        .execute(db)
        .await?;
    Ok(())
}
