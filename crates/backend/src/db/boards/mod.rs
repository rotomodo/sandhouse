//! Boards and their members. A `board_members` row with no `joined_at` is a
//! request to join; the owner has a row like everyone else, with the
//! `owner` role. Invites, the other way round, are `board_invites` rows
//! until they're taken up. Whoever joins, however, gets the board's
//! `default_role`.
//!
//! "Managers" below are members whose role lets people in
//! (`Permission::Invite`). What a member's role allows is worked out by the
//! database's `board_member_permissions()`, so queries that need to know
//! can ask it too; see `models::permission`.

use sqlx::{Acquire, PgExecutor, PgPool, Postgres, Transaction, types::Uuid};

use super::Affects;
use models::{
    board::{
        Access, Board, BoardBackground, BoardImageKind, BoardLook, BoardMember, BoardPost, BoardSettings, BoardTheme,
        JoinPolicy, JoinRequest, Membership, Permissions, Role, RoleRef, Visibility,
    },
    user::PublicUser,
};

mod activity;
mod discover;
pub mod invite_links;
mod members;
mod roles;
mod settings;

pub use activity::*;
pub use discover::*;
pub use members::*;
pub use roles::*;
pub use settings::*;

/// A member's `Access` from what the queries here read: their built-in
/// role (`None` unless they've joined), their custom role, and the
/// database's `board_member_permissions()`.
fn access_from(role: Option<Role>, custom: Option<(Uuid, String)>, permissions: &[String]) -> Option<Access> {
    let role = role?;
    let permissions = Permissions::from_slugs(permissions);
    Some(match custom {
        Some((id, name)) if role != Role::Owner => Access { role, custom_role: Some(id), role_name: name, permissions },
        _ => Access::builtin(role, permissions),
    })
}

/// How a board looks, from its columns and when its pictures were
/// uploaded (`None` if it has none).
fn look_from(
    board: Uuid,
    color: Option<i16>,
    theme: &str,
    background: &str,
    icon_version: Option<i64>,
    background_version: Option<i64>,
) -> BoardLook {
    BoardLook {
        image_url: icon_version.map(|version| BoardImageKind::Icon.url(board, version)),
        color,
        theme: BoardTheme::from_slug(theme),
        background: BoardBackground::from_slug(background),
        background_url: background_version.map(|version| BoardImageKind::Background.url(board, version)),
    }
}

/// Makes a board with `owner` as its first member, and the channels every
/// board starts with: `#general` and a voice channel.
pub async fn create(db: impl Acquire<'_, Database = Postgres>, owner: Uuid, name: &str) -> sqlx::Result<Uuid> {
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!("INSERT INTO boards (owner_id, name) VALUES ($1, $2) RETURNING id", owner, name,)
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

/// How many boards `owner` owns.
pub async fn owned_count(db: &PgPool, owner: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM boards WHERE owner_id = $1"#, owner).fetch_one(db).await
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

/// Who owns the board; `None` if there's no such board.
pub async fn owner(db: impl PgExecutor<'_>, board: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT owner_id FROM boards WHERE id = $1", board).fetch_optional(db).await
}

/// The board's page as `viewer` sees it: requests only for managers.
pub async fn find(db: &PgPool, viewer: Option<Uuid>, id: Uuid) -> sqlx::Result<Option<Board>> {
    let Some(board) = sqlx::query!(
        r#"SELECT b.id, b.name, b.description, b.color, b.theme, b.background,
                  b.visibility AS "visibility: Visibility", b.join_policy AS "join_policy: JoinPolicy",
                  b.created_at, b.show_meetings, b.owner_id, u.username, u.avatar_url,
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'icon') AS icon_version,
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'background') AS background_version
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
        r#"SELECT u.id, u.username, u.avatar_url, m.requested_at, m.joined_at, m.declined_at
           FROM board_members m JOIN users u ON u.id = m.user_id
           WHERE m.board_id = $1
           ORDER BY m.user_id = $2 DESC, m.joined_at, m.requested_at"#,
        id,
        board.owner_id,
    )
    .fetch_all(db);
    let access = async {
        match viewer {
            Some(viewer) => member_access(db, id, viewer).await,
            None => Ok(None),
        }
    };
    let (rows, access) = tokio::try_join!(rows, access)?;

    let is_owner = viewer == Some(board.owner_id);
    let manages = access.as_ref().is_some_and(|access| access.can(models::board::Permission::Invite));
    let mut membership = Membership::None;
    let mut members = Vec::new();
    let mut requests = Vec::new();
    for row in rows {
        let user = PublicUser::new(row.id, row.username, row.avatar_url);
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

    // A private board shows outsiders its name and owner, nothing more.
    let visibility = board.visibility;
    let hidden = visibility == Visibility::Private && !membership.is_member();
    if hidden {
        members.clear();
        requests.clear();
    }
    Ok(Some(Board {
        id: board.id,
        look: look_from(
            board.id,
            board.color,
            &board.theme,
            &board.background,
            board.icon_version,
            board.background_version,
        ),
        name: board.name,
        description: if hidden { String::new() } else { board.description },
        visibility,
        join_policy: board.join_policy,
        owner: PublicUser::new(board.owner_id, board.username, board.avatar_url),
        members,
        requests,
        membership,
        access,
        show_meetings: board.show_meetings,
        created_at: board.created_at,
    }))
}

/// Who's on the board in what role, the roles and what each allows, and
/// what people who join start as; `None` if there's no such board.
pub async fn settings(db: &PgPool, board: Uuid) -> sqlx::Result<Option<BoardSettings>> {
    let Some(board_row) = sqlx::query!(
        r#"SELECT default_role AS "role: Role", default_custom_role_id, show_meetings, mcp_enabled,
                  name, description, color, theme, background, visibility AS "visibility: Visibility",
                  join_policy AS "join_policy: JoinPolicy",
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'icon') AS icon_version,
                  (SELECT (extract(epoch FROM i.updated_at) * 1000)::bigint FROM board_images i
                   WHERE i.board_id = b.id AND i.kind = 'background') AS background_version
           FROM boards b WHERE id = $1"#,
        board
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let rows = sqlx::query!(
        r#"SELECT u.id, u.username, u.avatar_url, m.role AS "role: Role", m.joined_at AS "joined_at!",
                  c.id AS "custom_id?", c.name AS "custom_name?",
                  board_member_permissions(m.board_id, m.user_id) AS "permissions!"
           FROM board_members m JOIN users u ON u.id = m.user_id
           LEFT JOIN board_custom_roles c ON c.id = m.custom_role_id
           WHERE m.board_id = $1 AND m.joined_at IS NOT NULL
           ORDER BY m.role = 'owner' DESC, m.joined_at, u.id"#,
        board,
    )
    .fetch_all(db)
    .await?;
    let members: Vec<BoardMember> = rows
        .into_iter()
        .filter_map(|row| {
            let access = access_from(Some(row.role), row.custom_id.zip(row.custom_name), &row.permissions)?;
            Some(BoardMember {
                user: PublicUser::new(row.id, row.username, row.avatar_url),
                access,
                joined_at: row.joined_at,
            })
        })
        .collect();
    let builtin_roles = roles::builtin_roles(db, board, &members).await?;
    let custom_roles = custom_roles(db, board).await?;
    let default_role = match board_row.default_custom_role_id {
        Some(id) => RoleRef::Custom(id),
        None => RoleRef::Builtin(board_row.role),
    };
    Ok(Some(BoardSettings {
        members,
        default_role,
        builtin_roles,
        custom_roles,
        look: look_from(
            board,
            board_row.color,
            &board_row.theme,
            &board_row.background,
            board_row.icon_version,
            board_row.background_version,
        ),
        name: board_row.name,
        description: board_row.description,
        visibility: board_row.visibility,
        join_policy: board_row.join_policy,
        show_meetings: board_row.show_meetings,
        mcp_enabled: board_row.mcp_enabled,
    }))
}

/// The posts about the board, newest first, open and closed.
pub async fn posts_about(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<BoardPost>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.title, p.status = 'open' AS "open!", p.author_id = $2 AS "mine!", p.created_at,
                  u.id AS author_id, u.username, u.avatar_url
           FROM posts p JOIN users u ON u.id = p.author_id
           WHERE p.board_id = $1
           ORDER BY p.created_at DESC, p.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| BoardPost {
            id: row.id,
            title: row.title,
            author: PublicUser::new(row.author_id, row.username, row.avatar_url),
            open: row.open,
            mine: row.mine,
            created_at: row.created_at,
        })
        .collect())
}

/// Takes the board off a post about it; the post stays. False if it
/// wasn't about the board.
pub async fn unlink_post(db: &PgPool, board: Uuid, post: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("UPDATE posts SET board_id = NULL WHERE id = $1 AND board_id = $2", post, board).one(db).await
}

/// Starts a transaction holding the board's row, so moves on one board (of
/// spaces, pages, work items) take turns and can't interleave their
/// renumbering.
pub(crate) async fn lock_board(db: &PgPool, board: Uuid) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = db.begin().await?;
    hold_board(&mut tx, board).await?;
    Ok(tx)
}

/// `lock_board`, in a transaction already started (before it locks
/// anything else, so it takes its turn as `lock_board` does).
pub(crate) async fn hold_board(tx: &mut Transaction<'_, Postgres>, board: Uuid) -> sqlx::Result<()> {
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board).fetch_optional(&mut **tx).await?;
    Ok(())
}

/// Deletes the board, with everything in it and the posts about it, if
/// `owner` owns it.
pub async fn delete(db: &PgPool, board: Uuid, owner: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM boards WHERE id = $1 AND owner_id = $2", board, owner).one(db).await
}
