//! Who's on a board and how they get on it: requests to join, invites,
//! letting people in and taking them off.

use sqlx::{Acquire, PgConnection, PgExecutor, PgPool, Postgres, types::Uuid};

use super::{access_from, membership_from};
use crate::db::{Affects, blocks, inbox};
use models::{
    board::{Access, BoardMember, JoinPolicy, MEMBERS_PAGE, MemberOrder, Membership, Role},
    inbox::{Invited, NoticeKind},
    user::PublicUser,
};

/// Where `user` stands with the board; `None` if there's no such board.
pub async fn membership(db: impl PgExecutor<'_>, board: Uuid, user: Uuid) -> sqlx::Result<Option<Membership>> {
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

/// Where `user` stands with the board and, if they're on it, their role
/// and what it allows; `None` if there's no such board.
pub async fn access(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<(Membership, Option<Access>)>> {
    let row = sqlx::query!(
        r#"SELECT CASE WHEN m.user_id IS NULL THEN NULL
                       WHEN m.joined_at IS NULL THEN 'requested'
                       WHEN m.user_id = b.owner_id THEN 'owner'
                       ELSE 'member' END AS membership,
                  CASE WHEN m.joined_at IS NULL THEN NULL
                       WHEN m.user_id = b.owner_id THEN 'owner'::board_role
                       ELSE m.role END AS "role: Role",
                  c.id AS "custom_id?", c.name AS "custom_name?",
                  board_member_permissions(b.id, $2) AS "permissions!"
           FROM boards b
           LEFT JOIN board_members m ON m.board_id = b.id AND m.user_id = $2
           LEFT JOIN board_custom_roles c ON c.id = m.custom_role_id
           WHERE b.id = $1"#,
        board,
        user,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| {
        let custom = row.custom_id.zip(row.custom_name);
        (membership_from(row.membership.as_deref()), access_from(row.role, custom, &row.permissions))
    }))
}

/// What a member on the board may do; `None` unless they've joined.
pub async fn member_access(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Option<Access>> {
    Ok(access(db, board, user).await?.and_then(|(_, access)| access))
}

/// A board someone has joined, with what `Actor` decides their reach
/// from (`Actor::reach_from`), as `reached` reads it.
#[derive(Clone, Debug)]
pub struct Reached {
    pub id: Uuid,
    pub name: String,
    /// What they may do there (`member_access`).
    pub access: Access,
    /// Whether MCP clients may work in it (`mcp_enabled`).
    pub mcp_enabled: bool,
}

/// The boards `user` has joined (only those in `only`, if given), each with
/// their access there and its MCP switch, in the order they joined them:
/// one query however many, where `member_access` and `mcp_enabled` would
/// be two a board.
pub async fn reached(db: &PgPool, user: Uuid, only: Option<&[Uuid]>) -> sqlx::Result<Vec<Reached>> {
    let rows = sqlx::query!(
        r#"SELECT b.id, b.name, b.mcp_enabled,
                  CASE WHEN m.user_id = b.owner_id THEN 'owner'::board_role ELSE m.role END AS "role!: Role",
                  c.id AS "custom_id?", c.name AS "custom_name?",
                  board_member_permissions(b.id, $1) AS "permissions!"
           FROM board_members m
           JOIN boards b ON b.id = m.board_id
           LEFT JOIN board_custom_roles c ON c.id = m.custom_role_id
           WHERE m.user_id = $1 AND m.joined_at IS NOT NULL
             AND ($2::uuid[] IS NULL OR m.board_id = ANY($2))
           ORDER BY m.joined_at, b.id"#,
        user,
        only,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let custom = row.custom_id.zip(row.custom_name);
            let access = access_from(Some(row.role), custom, &row.permissions)?;
            Some(Reached { id: row.id, name: row.name, access, mcp_enabled: row.mcp_enabled })
        })
        .collect())
}

/// A page of who's on the board in what role, for its overview: `None` if
/// there's no such board, or `viewer` may not see who's on it (a private
/// board they haven't joined). In `MemberOrder::Role`, the owner first,
/// then whoever's role allows most, then by name; in `Recent`, whoever
/// joined last first. `MEMBERS_PAGE` at a time, from `offset`.
///
/// Each member's permissions are worked out in the one query (as
/// `board_member_permissions` does for one), joined rather than a call per
/// row, so sorting a whole board by them is one pass over its members
/// (`board_members`' primary key starts with `board_id`).
pub async fn members_page(
    db: &PgPool,
    board: Uuid,
    viewer: Option<Uuid>,
    order: MemberOrder,
    offset: i64,
) -> sqlx::Result<Option<Vec<BoardMember>>> {
    let allowed = sqlx::query_scalar!(
        r#"SELECT b.visibility = 'public' OR EXISTS (
                      SELECT 1 FROM board_members m
                      WHERE m.board_id = b.id AND m.user_id = $2 AND m.joined_at IS NOT NULL
                  ) AS "allowed!"
           FROM boards b WHERE b.id = $1"#,
        board,
        viewer,
    )
    .fetch_optional(db)
    .await?;
    if allowed != Some(true) {
        return Ok(None);
    }

    let rows = sqlx::query!(
        r#"WITH listed AS (
               SELECT u.id, u.username, u.avatar_url, m.joined_at,
                      CASE WHEN m.user_id = b.owner_id THEN 'owner'::board_role ELSE m.role END AS role,
                      c.id AS custom_id, c.name AS custom_name,
                      CASE WHEN m.user_id = b.owner_id OR m.role = 'owner' THEN builtin_role_permissions('owner')
                           WHEN c.id IS NOT NULL THEN c.permissions
                           ELSE coalesce(o.permissions, builtin_role_permissions(m.role)) END AS permissions
               FROM board_members m
               JOIN boards b ON b.id = m.board_id
               JOIN users u ON u.id = m.user_id
               LEFT JOIN board_custom_roles c ON c.id = m.custom_role_id
               LEFT JOIN board_role_permissions o ON o.board_id = m.board_id AND o.role = m.role
               WHERE m.board_id = $1 AND m.joined_at IS NOT NULL
           )
           SELECT id AS "id!", username, avatar_url, joined_at AS "joined_at!", role AS "role!: Role",
                  custom_id AS "custom_id?", custom_name AS "custom_name?", permissions AS "permissions!"
           FROM listed
           ORDER BY CASE WHEN $2 THEN joined_at END DESC NULLS LAST,
                    role = 'owner' DESC, cardinality(permissions) DESC, lower(username) NULLS LAST, id
           LIMIT $3 OFFSET $4"#,
        board,
        order == MemberOrder::Recent,
        MEMBERS_PAGE,
        offset,
    )
    .fetch_all(db)
    .await?;
    Ok(Some(
        rows.into_iter()
            .filter_map(|row| {
                let access = access_from(Some(row.role), row.custom_id.zip(row.custom_name), &row.permissions)?;
                Some(BoardMember {
                    user: PublicUser::new(row.id, row.username, row.avatar_url),
                    access,
                    joined_at: row.joined_at,
                })
            })
            .collect(),
    ))
}

/// Asks to join, and says whether that's new. Does nothing if `user` is
/// already on it or has asked, even if that ask was declined. Callers check
/// the board exists.
pub async fn request(db: impl PgExecutor<'_>, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("INSERT INTO board_members (board_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING", board, user,)
        .one(db)
        .await
}

/// A manager (`by`) asks `user` onto the board. If `user` had asked to join
/// (and wasn't turned down), that's an answer, and they're in. `None`
/// unless `by` manages the board. Callers check `user` exists and isn't
/// blocked.
pub async fn invite(
    db: impl Acquire<'_, Database = Postgres>,
    board: Uuid,
    by: Uuid,
    user: Uuid,
) -> sqlx::Result<Option<Invited>> {
    let mut tx = db.begin().await?;
    let manages = sqlx::query_scalar!(
        r#"SELECT coalesce('members.invite' = ANY (board_member_permissions($1, $2)), false) AS "manages!""#,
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
                "UPDATE board_members m SET joined_at = now(),
                     role = CASE WHEN b.default_custom_role_id IS NULL THEN b.default_role ELSE 'viewer' END,
                     custom_role_id = b.default_custom_role_id
                 FROM boards b WHERE b.id = m.board_id AND m.board_id = $1 AND m.user_id = $2",
                board,
                user,
            )
            .execute(&mut *tx)
            .await?;
            Invited::Joined
        }
        _ => {
            let sent = sqlx::query!(
                "INSERT INTO board_invites (board_id, user_id, invited_by) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
                board,
                user,
                by,
            )
            .one(&mut *tx)
            .await?;
            if sent { Invited::Sent } else { Invited::AlreadyInvited }
        }
    };
    tx.commit().await?;
    Ok(Some(invited))
}

/// Takes up an invite: `user` is on the board now, even if they'd been
/// turned down before. Returns who invited them, or `None` if there's no
/// invite (`Some(None)` if the inviter has since deleted their account).
pub async fn accept_invite(
    db: impl Acquire<'_, Database = Postgres>,
    board: Uuid,
    user: Uuid,
) -> sqlx::Result<Option<Option<Uuid>>> {
    let mut tx = db.begin().await?;
    let invite = sqlx::query_scalar!(
        "DELETE FROM board_invites WHERE board_id = $1 AND user_id = $2 RETURNING invited_by",
        board,
        user,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if invite.is_some() {
        add_member(&mut *tx, board, user).await?;
    }
    tx.commit().await?;
    Ok(invite)
}

/// Puts `user` on the board in its default role, even if they'd asked and
/// been turned down; a member already keeps their role. For invites,
/// whichever way they came.
pub(super) async fn add_member(db: impl PgExecutor<'_>, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO board_members (board_id, user_id, joined_at, role, custom_role_id)
         SELECT $1, $2, now(),
                CASE WHEN default_custom_role_id IS NULL THEN default_role ELSE 'viewer' END,
                default_custom_role_id
         FROM boards WHERE id = $1
         ON CONFLICT (board_id, user_id) DO UPDATE
         SET joined_at = COALESCE(board_members.joined_at, now()),
             role = CASE WHEN board_members.joined_at IS NULL THEN EXCLUDED.role ELSE board_members.role END,
             custom_role_id = CASE WHEN board_members.joined_at IS NULL THEN EXCLUDED.custom_role_id
                                   ELSE board_members.custom_role_id END,
             declined_at = NULL",
        board,
        user,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Turns an invite down; the inviter isn't told. False if there wasn't one.
pub async fn decline_invite(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM board_invites WHERE board_id = $1 AND user_id = $2", board, user).one(db).await
}

/// Takes back a request to join, or leaves. The owner can't leave, and a
/// declined request stays (so the person can't keep asking), though to them
/// it looks taken back.
pub async fn withdraw(db: impl PgExecutor<'_>, board: Uuid, user: Uuid) -> sqlx::Result<()> {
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
    sqlx::query!(
        "UPDATE board_members m SET joined_at = now(), declined_at = NULL,
             role = CASE WHEN b.default_custom_role_id IS NULL THEN b.default_role ELSE 'viewer' END,
             custom_role_id = b.default_custom_role_id
         FROM boards b
         WHERE m.board_id = $1 AND m.user_id = $3 AND m.joined_at IS NULL
           AND b.id = m.board_id
           AND 'members.invite' = ANY (board_member_permissions($1, $2))",
        board,
        by,
        user,
    )
    .one(db)
    .await
}

/// Hides `user`'s request from the managers. They aren't told. False
/// unless `by` manages the board and the request is pending.
pub async fn decline(db: &PgPool, board: Uuid, by: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE board_members m SET declined_at = now()
         WHERE m.board_id = $1 AND m.user_id = $3 AND m.joined_at IS NULL AND m.declined_at IS NULL
           AND 'members.invite' = ANY (board_member_permissions($1, $2))",
        board,
        by,
        user,
    )
    .one(db)
    .await
}

/// Takes a member off the board. Never the owner. They can ask to join
/// again. False if they weren't on it.
pub async fn remove(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM board_members
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role <> 'owner'",
        board,
        user,
    )
    .one(db)
    .await
}

/// `user` joins a board anyone can join, at once, in its default role.
/// False if it isn't one, or they asked before and were turned down.
pub async fn join_open(db: impl PgExecutor<'_>, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "INSERT INTO board_members (board_id, user_id, joined_at, role, custom_role_id)
         SELECT id, $2, now(),
                CASE WHEN default_custom_role_id IS NULL THEN default_role ELSE 'viewer' END,
                default_custom_role_id
         FROM boards WHERE id = $1 AND visibility = 'public' AND join_policy = 'open'
         ON CONFLICT (board_id, user_id) DO UPDATE
         SET joined_at = now(), role = EXCLUDED.role, custom_role_id = EXCLUDED.custom_role_id
         WHERE board_members.joined_at IS NULL AND board_members.declined_at IS NULL",
        board,
        user,
    )
    .one(db)
    .await
}

/// What came of asking to join (`join`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Joining {
    NoBoard,
    /// They and the board's owner have blocked one another.
    Blocked,
    /// Only an invite gets anyone in.
    InviteOnly,
    /// A board anyone can join, but they asked before and were turned down.
    Refused,
    /// Where they stand now.
    Now(Membership),
}

/// `user` asks to join. Invited, they take the invite up; on a board
/// anyone can join, they're in at once; on one that takes requests, the
/// managers hear of it. Already on it, or already asked, it changes
/// nothing. Every write, notices included, in one transaction.
pub async fn join(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<Joining> {
    let mut tx = db.begin().await?;
    match membership(&mut *tx, board, user).await? {
        None => return Ok(Joining::NoBoard),
        Some(Membership::None) => {}
        Some(already) => return Ok(Joining::Now(already)),
    }
    if blocks::with_board_owner(&mut *tx, board, user).await? {
        return Ok(Joining::Blocked);
    }
    if let Some(inviter) = accept_invite(&mut *tx, board, user).await? {
        joined(&mut tx, board, user, inviter).await?;
        tx.commit().await?;
        return Ok(Joining::Now(Membership::Member));
    }
    let joining = match super::join_policy(&mut *tx, board).await? {
        None => return Ok(Joining::NoBoard),
        Some(JoinPolicy::Invite) => return Ok(Joining::InviteOnly),
        Some(JoinPolicy::Open) => {
            if !join_open(&mut *tx, board, user).await? {
                return Ok(Joining::Refused);
            }
            joined(&mut tx, board, user, None).await?;
            Joining::Now(Membership::Member)
        }
        Some(JoinPolicy::Request) => {
            if request(&mut *tx, board, user).await? {
                inbox::notify_managers(&mut *tx, board, NoticeKind::JoinRequest, user).await?;
            }
            Joining::Now(Membership::Requested)
        }
    };
    tx.commit().await?;
    Ok(joining)
}

/// Takes up an invite (`accept_invite`) and tells whoever should hear of
/// it, in one go. False if there's no invite.
pub async fn take_invite(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let Some(inviter) = accept_invite(&mut *tx, board, user).await? else {
        return Ok(false);
    };
    joined(&mut tx, board, user, inviter).await?;
    tx.commit().await?;
    Ok(true)
}

/// Tells the board's owner `member` joined, and whoever invited them if
/// that was someone else.
pub(super) async fn joined(
    conn: &mut PgConnection,
    board: Uuid,
    member: Uuid,
    inviter: Option<Uuid>,
) -> sqlx::Result<()> {
    inbox::notify_owner(&mut *conn, board, NoticeKind::MemberJoined, member).await?;
    let owner = super::owner(&mut *conn, board).await?;
    if let Some(inviter) = inviter.filter(|inviter| Some(*inviter) != owner && *inviter != member) {
        inbox::notify(&mut *conn, &[inviter], NoticeKind::MemberJoined, board, member, None).await?;
    }
    Ok(())
}

/// Takes back a request to join, or leaves (`withdraw`), and drops the
/// managers' notice of the request, in one go.
pub async fn leave(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<()> {
    let mut tx = db.begin().await?;
    withdraw(&mut *tx, board, user).await?;
    inbox::forget_request(&mut *tx, board, user).await?;
    tx.commit().await
}

/// `invite`, and when that sent a new invite, the notice that tells
/// `user` of it, in one go.
pub async fn invite_and_tell(db: &PgPool, board: Uuid, by: Uuid, user: Uuid) -> sqlx::Result<Option<Invited>> {
    let mut tx = db.begin().await?;
    let invited = invite(&mut *tx, board, by, user).await?;
    if invited == Some(Invited::Sent) {
        inbox::notify(&mut *tx, &[user], NoticeKind::BoardInvite, board, by, None).await?;
    }
    tx.commit().await?;
    Ok(invited)
}
