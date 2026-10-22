//! Boards and their members. A `board_members` row with no `joined_at` is a
//! request to join; the owner has a row like everyone else, with the
//! `owner` role. Invites, the other way round, are `board_invites` rows
//! until they're taken up. Whoever joins, however, gets the board's
//! `default_role`.
//!
//! "Managers" below are the owner and admins (`Permission::Manage`): they
//! let people in, invite them, and change their roles.

use sqlx::{PgPool, types::Uuid};

use crate::models::{
    board::{ACTIVE_TIMEOUT_SECS, Board, BoardMember, BoardSettings, BoardSummary, JoinRequest, Membership, MyBoards, Role},
    inbox::Invited,
    user::PublicUser,
};

/// Makes a board with `owner` as its first member, and the channels every
/// board starts with: `#general` and a voice channel.
pub async fn create(db: &PgPool, owner: Uuid, name: &str) -> sqlx::Result<Uuid> {
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO boards (owner_id, name) VALUES ($1, $2) RETURNING id",
        owner,
        name,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO board_members (board_id, user_id, joined_at, role) VALUES ($1, $2, now(), 'owner')",
        id,
        owner,
    )
    .execute(&mut *tx)
    .await?;
    // Voice a moment after text, so the two keep their order (channels list
    // oldest first).
    sqlx::query!(
        "INSERT INTO board_channels (board_id, kind, name, created_at)
         VALUES ($1, 'text', 'general', now()), ($1, 'voice', 'Lounge', now() + interval '1 microsecond')",
        id,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// Reads what the queries here and in `posts` compute for a member row:
/// 'requested', 'member', 'owner', or nothing.
pub fn membership_from(value: Option<&str>) -> Membership {
    match value {
        Some("owner") => Membership::Owner,
        Some("member") => Membership::Member,
        Some("requested") => Membership::Requested,
        _ => Membership::None,
    }
}

/// Where `user` stands with the board; `None` if there's no such board.
pub async fn membership(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<Membership>> {
    let row = sqlx::query!(
        r#"SELECT CASE WHEN m.user_id IS NULL THEN NULL
                       WHEN m.joined_at IS NULL THEN 'requested'
                       WHEN m.user_id = b.owner_id THEN 'owner'
                       ELSE 'member' END AS membership
           FROM boards b
           LEFT JOIN board_members m ON m.board_id = b.id AND m.user_id = $2
           WHERE b.id = $1"#,
        board,
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| membership_from(row.membership.as_deref())))
}

/// Where `user` stands with the board and, if they're on it, their role;
/// `None` if there's no such board.
pub async fn access(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<(Membership, Option<Role>)>> {
    let row = sqlx::query!(
        r#"SELECT CASE WHEN m.user_id IS NULL THEN NULL
                       WHEN m.joined_at IS NULL THEN 'requested'
                       WHEN m.user_id = b.owner_id THEN 'owner'
                       ELSE 'member' END AS membership,
                  CASE WHEN m.joined_at IS NULL THEN NULL
                       WHEN m.user_id = b.owner_id THEN 'owner'::board_role
                       ELSE m.role END AS "role: Role"
           FROM boards b
           LEFT JOIN board_members m ON m.board_id = b.id AND m.user_id = $2
           WHERE b.id = $1"#,
        board,
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (membership_from(row.membership.as_deref()), row.role)))
}

/// Asks to join, and says whether that's new. Does nothing if `user` is
/// already on it or has asked, even if that ask was declined. Callers check
/// the board exists.
pub async fn request(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "INSERT INTO board_members (board_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A manager (`by`) asks `user` onto the board. If `user` had asked to join
/// (and wasn't turned down), that's an answer, and they're in. `None`
/// unless `by` manages the board. Callers check `user` exists and isn't
/// blocked.
pub async fn invite(db: &PgPool, board: Uuid, by: Uuid, user: Uuid) -> sqlx::Result<Option<Invited>> {
    let mut tx = db.begin().await?;
    let manages = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM board_members
               WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role IN ('admin', 'owner')
           ) AS "manages!""#,
        board,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !manages {
        return Ok(None);
    }
    let member = sqlx::query!(
        "SELECT joined_at, declined_at FROM board_members WHERE board_id = $1 AND user_id = $2",
        board,
        user,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let invited = match member {
        Some(row) if row.joined_at.is_some() => Invited::AlreadyMember,
        Some(row) if row.declined_at.is_none() => {
            sqlx::query!(
                "UPDATE board_members m SET joined_at = now(), role = b.default_role
                 FROM boards b WHERE b.id = m.board_id AND m.board_id = $1 AND m.user_id = $2",
                board,
                user,
            )
            .execute(&mut *tx)
            .await?;
            Invited::Joined
        }
        _ => {
            let result = sqlx::query!(
                "INSERT INTO board_invites (board_id, user_id, invited_by) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
                board,
                user,
                by,
            )
            .execute(&mut *tx)
            .await?;
            match result.rows_affected() {
                1 => Invited::Sent,
                _ => Invited::AlreadyInvited,
            }
        }
    };
    tx.commit().await?;
    Ok(Some(invited))
}

/// Takes up an invite: `user` is on the board now, even if they'd been
/// turned down before. Returns who invited them, or `None` if there's no
/// invite (`Some(None)` if the inviter has since deleted their account).
pub async fn accept_invite(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<Option<Uuid>>> {
    let mut tx = db.begin().await?;
    let invite = sqlx::query_scalar!(
        "DELETE FROM board_invites WHERE board_id = $1 AND user_id = $2 RETURNING invited_by",
        board,
        user,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if invite.is_some() {
        sqlx::query!(
            "INSERT INTO board_members (board_id, user_id, joined_at, role)
             SELECT $1, $2, now(), default_role FROM boards WHERE id = $1
             ON CONFLICT (board_id, user_id) DO UPDATE
             SET joined_at = COALESCE(board_members.joined_at, now()),
                 role = CASE WHEN board_members.joined_at IS NULL THEN EXCLUDED.role ELSE board_members.role END,
                 declined_at = NULL",
            board,
            user,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(invite)
}

/// Turns an invite down; the inviter isn't told. False if there wasn't one.
pub async fn decline_invite(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!("DELETE FROM board_invites WHERE board_id = $1 AND user_id = $2", board, user)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Who owns the board; `None` if there's no such board.
pub async fn owner(db: &PgPool, board: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT owner_id FROM boards WHERE id = $1", board).fetch_optional(db).await
}

/// Takes back a request to join, or leaves. The owner can't leave, and a
/// declined request stays (so the person can't keep asking), though to them
/// it looks taken back.
pub async fn withdraw(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM board_members m USING boards b
         WHERE m.board_id = $1 AND m.user_id = $2 AND b.id = m.board_id
           AND m.user_id <> b.owner_id AND m.declined_at IS NULL",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Lets `user` in, in the board's default role. False unless `by` manages
/// the board and `user` asked.
pub async fn accept(db: &PgPool, board: Uuid, by: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE board_members m SET joined_at = now(), declined_at = NULL, role = b.default_role
         FROM boards b
         WHERE m.board_id = $1 AND m.user_id = $3 AND m.joined_at IS NULL
           AND b.id = m.board_id
           AND EXISTS (SELECT 1 FROM board_members x
                       WHERE x.board_id = $1 AND x.user_id = $2 AND x.joined_at IS NOT NULL
                         AND x.role IN ('admin', 'owner'))",
        board,
        by,
        user,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Hides `user`'s request from the managers. They aren't told. False
/// unless `by` manages the board and the request is pending.
pub async fn decline(db: &PgPool, board: Uuid, by: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE board_members m SET declined_at = now()
         WHERE m.board_id = $1 AND m.user_id = $3 AND m.joined_at IS NULL AND m.declined_at IS NULL
           AND EXISTS (SELECT 1 FROM board_members x
                       WHERE x.board_id = $1 AND x.user_id = $2 AND x.joined_at IS NOT NULL
                         AND x.role IN ('admin', 'owner'))",
        board,
        by,
        user,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// The board's page as `viewer` sees it: requests only for managers.
pub async fn find(db: &PgPool, viewer: Option<Uuid>, id: Uuid) -> sqlx::Result<Option<Board>> {
    let Some(board) = sqlx::query!(
        r#"SELECT b.id, b.name, b.created_at, b.show_meetings, b.owner_id, u.username, u.avatar_url
           FROM boards b JOIN users u ON u.id = b.owner_id
           WHERE b.id = $1"#,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };

    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, m.requested_at, m.joined_at, m.declined_at, m.role AS "role: Role"
           FROM board_members m JOIN users u ON u.id = m.user_id
           WHERE m.board_id = $1
           ORDER BY m.user_id = $2 DESC, m.joined_at, m.requested_at"#,
        id,
        board.owner_id,
    )
    .fetch_all(db)
    .await?;

    let is_owner = viewer == Some(board.owner_id);
    let role = rows
        .iter()
        .find(|row| Some(row.id) == viewer && row.joined_at.is_some())
        .map(|row| if is_owner { Role::Owner } else { row.role });
    let manages = role.is_some_and(|role| role >= Role::Admin);
    let mut membership = Membership::None;
    let mut members = Vec::new();
    let mut requests = Vec::new();
    for row in rows {
        let user = PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url };
        if Some(user.id) == viewer {
            membership = match (row.joined_at, is_owner) {
                (None, _) => Membership::Requested,
                (Some(_), true) => Membership::Owner,
                (Some(_), false) => Membership::Member,
            };
        }
        match (row.joined_at, row.declined_at) {
            (Some(_), _) => members.push(user),
            (None, None) if manages => requests.push(JoinRequest { user, requested_at: row.requested_at }),
            _ => {}
        }
    }

    Ok(Some(Board {
        id: board.id,
        name: board.name,
        owner: PublicUser { id: board.owner_id, username: board.username, avatar_url: board.avatar_url },
        members,
        requests,
        membership,
        role,
        show_meetings: board.show_meetings,
        created_at: board.created_at,
    }))
}

/// Who's on the board in what role, and what people who join start as;
/// `None` if there's no such board.
pub async fn settings(db: &PgPool, board: Uuid) -> sqlx::Result<Option<BoardSettings>> {
    let Some(board_row) =
        sqlx::query!(r#"SELECT default_role AS "role: Role", show_meetings FROM boards WHERE id = $1"#, board)
            .fetch_optional(db)
            .await?
    else {
        return Ok(None);
    };
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, m.role AS "role: Role", m.joined_at AS "joined_at!"
           FROM board_members m JOIN users u ON u.id = m.user_id
           WHERE m.board_id = $1 AND m.joined_at IS NOT NULL
           ORDER BY m.role = 'owner' DESC, m.joined_at, u.id"#,
        board,
    )
    .fetch_all(db)
    .await?;
    let members = rows
        .into_iter()
        .map(|row| BoardMember {
            user: PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url },
            role: row.role,
            joined_at: row.joined_at,
        })
        .collect();
    Ok(Some(BoardSettings { members, default_role: board_row.role, show_meetings: board_row.show_meetings }))
}

/// A member's role now, if they're on the board.
pub async fn role(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<Role>> {
    sqlx::query_scalar!(
        r#"SELECT role AS "role: Role" FROM board_members
           WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL"#,
        board,
        user,
    )
    .fetch_optional(db)
    .await
}

/// Gives a member another role. Never the owner's row, and never `owner`;
/// callers check the one asking may (`Role::can_assign`). False if they
/// aren't on the board.
pub async fn set_role(db: &PgPool, board: Uuid, user: Uuid, role: Role) -> sqlx::Result<bool> {
    if role == Role::Owner {
        return Ok(false);
    }
    let result = sqlx::query!(
        "UPDATE board_members SET role = $3
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role <> 'owner'",
        board,
        user,
        role as Role,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Takes a member off the board. Never the owner. They can ask to join
/// again. False if they weren't on it.
pub async fn remove(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM board_members
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role <> 'owner'",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// What people who join start as. Only viewer, collaborator or editor
/// (the table's check says so too); false otherwise.
pub async fn set_default_role(db: &PgPool, board: Uuid, role: Role) -> sqlx::Result<bool> {
    if !Role::DEFAULTS.contains(&role) {
        return Ok(false);
    }
    let result = sqlx::query!("UPDATE boards SET default_role = $2 WHERE id = $1", board, role as Role)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Whether the overview shows the "Coming up" card. False if there's no
/// such board.
pub async fn set_show_meetings(db: &PgPool, board: Uuid, show: bool) -> sqlx::Result<bool> {
    let result = sqlx::query!("UPDATE boards SET show_meetings = $2 WHERE id = $1", board, show)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// The boards `user` is on (not just asked to join).
pub async fn mine(db: &PgPool, user: Uuid) -> sqlx::Result<MyBoards> {
    let rows = sqlx::query!(
        r#"SELECT b.id, b.name, b.owner_id = $1 AS "owner!", m.last_visited_at, m.joined_at AS "joined_at!",
                  (SELECT count(*) FROM board_members x
                   WHERE x.board_id = b.id AND x.joined_at IS NOT NULL) AS "member_count!",
                  m.role IN ('admin', 'owner') AS "manages!",
                  CASE WHEN m.role IN ('admin', 'owner')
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
    let boards = rows
        .into_iter()
        .map(|row| BoardSummary {
            id: row.id,
            name: row.name,
            member_count: row.member_count,
            membership: if row.owner { Membership::Owner } else { Membership::Member },
            pending_count: row.pending_count,
            manages: row.manages,
        })
        .collect();
    Ok(MyBoards { boards, last_visited })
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

/// Notes that `user` has the board open right now. Does nothing unless
/// they're on it.
pub async fn seen(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE board_members SET last_seen_at = now()
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL",
        board,
        user,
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
    Ok(rows
        .into_iter()
        .map(|row| PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url })
        .collect())
}
