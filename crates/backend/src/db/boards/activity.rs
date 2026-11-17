//! Boards as a member uses them: theirs, which they opened last, and who
//! has one open now.

use sqlx::{PgPool, types::Uuid};

use models::{
    board::{
        ACTIVE_TIMEOUT_SECS, BoardImageKind, BoardSummary, JoinPolicy, LastPlace, Membership, MyBoards, Visibility,
    },
    user::PublicUser,
};

/// The boards `user` is on (not just asked to join).
pub async fn mine(db: &PgPool, user: Uuid) -> sqlx::Result<MyBoards> {
    let rows = sqlx::query!(
        r#"SELECT b.id, b.name, b.color, b.visibility AS "visibility: Visibility",
                  b.join_policy AS "join_policy: JoinPolicy",
                  b.owner_id = $1 AS "owner!", m.last_visited_at, m.last_place, m.joined_at AS "joined_at!",
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'icon') AS icon_version,
                  (SELECT count(*) FROM board_members x
                   WHERE x.board_id = b.id AND x.joined_at IS NOT NULL) AS "member_count!",
                  coalesce('members.invite' = ANY (board_member_permissions(b.id, $1)), false) AS "manages!",
                  coalesce(b.visibility = 'public' AND 'board.post' = ANY (board_member_permissions(b.id, $1)), false)
                      AS "can_post!",
                  CASE WHEN 'members.invite' = ANY (board_member_permissions(b.id, $1))
                       THEN (SELECT count(*) FROM board_members x
                             WHERE x.board_id = b.id AND x.joined_at IS NULL AND x.declined_at IS NULL)
                       ELSE 0 END AS "pending_count!"
           FROM board_members m JOIN boards b ON b.id = m.board_id
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL
           ORDER BY m.joined_at, b.id"#,
        user,
    )
    .fetch_all(db)
    .await?;

    // Option orders None first, so boards opened at some point beat ones
    // never opened, and among those the newest joined wins.
    let last_visited = rows.iter().max_by_key(|row| (row.last_visited_at, row.joined_at)).map(|row| row.id);
    let places =
        rows.iter().filter_map(|row| Some(LastPlace { board: row.id, path: row.last_place.clone()? })).collect();
    let boards = rows
        .into_iter()
        .map(|row| BoardSummary {
            id: row.id,
            name: row.name,
            image_url: row.icon_version.map(|version| BoardImageKind::Icon.url(row.id, version)),
            color: row.color,
            join_policy: row.join_policy.effective(row.visibility),
            member_count: row.member_count,
            membership: if row.owner { Membership::Owner } else { Membership::Member },
            pending_count: row.pending_count,
            manages: row.manages,
            can_post: row.can_post,
        })
        .collect();
    Ok(MyBoards { boards, last_visited, places })
}

/// Notes that `user` just opened the board. Does nothing unless they're on
/// it.
pub async fn visit(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE board_members SET last_visited_at = now()
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Notes where in the board `user` is (`path`, already checked to be a page
/// inside it), which also makes it the board they were in last. Does nothing
/// unless they're on it.
pub async fn place(db: &PgPool, board: Uuid, user: Uuid, path: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE board_members SET last_place = $3, last_visited_at = now()
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL",
        board,
        user,
        path,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Notes that `user` has `boards` open right now (`presence`), and tells
/// the side panel (`board_nav`) of each where they weren't active already,
/// so others see them arrive. Boards they're not on are left alone. One
/// statement.
pub async fn here(db: &PgPool, user: Uuid, boards: &[Uuid]) -> sqlx::Result<()> {
    if boards.is_empty() {
        return Ok(());
    }
    // `was` is read before the update, and locked, so two at once can't
    // both see someone as new.
    sqlx::query!(
        r#"WITH was AS (
               SELECT board_id, last_seen_at FROM board_members
               WHERE user_id = $1 AND board_id = ANY($2) AND joined_at IS NOT NULL
               FOR UPDATE
           ), noted AS (
               UPDATE board_members m SET last_seen_at = now()
               FROM was WHERE m.user_id = $1 AND m.board_id = was.board_id
           )
           SELECT notify_changed('board_nav', board_id) FROM was
           WHERE last_seen_at IS NULL OR last_seen_at <= now() - make_interval(secs => $3)"#,
        user,
        boards,
        ACTIVE_TIMEOUT_SECS as f64,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Takes `here` back: `user` no longer has `boards` open. Tells the side
/// panel of each where they were active, so others see them leave at once
/// rather than when it times out. One statement.
pub async fn gone(db: &PgPool, user: Uuid, boards: &[Uuid]) -> sqlx::Result<()> {
    if boards.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        r#"WITH left_now AS (
               UPDATE board_members SET last_seen_at = now() - make_interval(secs => $3)
               WHERE user_id = $1 AND board_id = ANY($2) AND joined_at IS NOT NULL
                 AND last_seen_at > now() - make_interval(secs => $3)
               RETURNING board_id
           )
           SELECT notify_changed('board_nav', board_id) FROM left_now"#,
        user,
        boards,
        ACTIVE_TIMEOUT_SECS as f64,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Members who've had the board open lately (see `ACTIVE_TIMEOUT_SECS`), in
/// the order they joined it.
pub async fn active(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<PublicUser>> {
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url
           FROM board_members m JOIN users u ON u.id = m.user_id
           WHERE m.board_id = $1 AND m.joined_at IS NOT NULL
             AND m.last_seen_at > now() - make_interval(secs => $2)
           ORDER BY m.joined_at, u.id"#,
        board,
        ACTIVE_TIMEOUT_SECS as f64,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| PublicUser::new(row.id, row.username, row.avatar_url)).collect())
}
