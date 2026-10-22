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

use sqlx::{PgPool, types::Uuid};

use crate::models::{
    board::{
        ACTIVE_TIMEOUT_SECS, Access, Board, BoardBackground, BoardImageKind, BoardLook, BoardMember, BoardSettings, BoardSummary,
        BoardPost, BoardTheme, BuiltinRole, CustomRole, CustomRoleInput, JoinPolicy, JoinRequest, Membership, MyBoards,
        Permissions, Role, RoleRef, Visibility,
    },
    inbox::Invited,
    user::PublicUser,
};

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
           AND 'members.invite' = ANY (board_member_permissions($1, $2))",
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
        r#"SELECT b.id, b.name, b.description, b.color, b.theme, b.background, b.visibility, b.join_policy,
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
    .fetch_all(db)
    .await?;

    let is_owner = viewer == Some(board.owner_id);
    let access = match viewer {
        Some(viewer) => member_access(db, id, viewer).await?,
        None => None,
    };
    let manages = access.as_ref().is_some_and(|access| access.can(crate::models::board::Permission::Invite));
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

    // A private board shows outsiders its name and owner, nothing more.
    let visibility = Visibility::from_slug(&board.visibility);
    let hidden = visibility == Visibility::Private && !membership.is_member();
    if hidden {
        members.clear();
        requests.clear();
    }
    Ok(Some(Board {
        id: board.id,
        look: look_from(board.id, board.color, &board.theme, &board.background, board.icon_version, board.background_version),
        name: board.name,
        description: if hidden { String::new() } else { board.description },
        visibility,
        join_policy: JoinPolicy::from_slug(&board.join_policy),
        owner: PublicUser { id: board.owner_id, username: board.username, avatar_url: board.avatar_url },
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
                  name, description, color, theme, background, visibility, join_policy,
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
                user: PublicUser { id: row.id, username: row.username, avatar_url: row.avatar_url },
                access,
                joined_at: row.joined_at,
            })
        })
        .collect();
    let builtin_roles = builtin_roles(db, board, &members).await?;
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
        visibility: Visibility::from_slug(&board_row.visibility),
        join_policy: JoinPolicy::from_slug(&board_row.join_policy),
        show_meetings: board_row.show_meetings,
        mcp_enabled: board_row.mcp_enabled,
    }))
}

/// Every built-in role as the board has it, least to most.
async fn builtin_roles(db: &PgPool, board: Uuid, members: &[BoardMember]) -> sqlx::Result<Vec<BuiltinRole>> {
    let changed = sqlx::query!(
        r#"SELECT role AS "role: Role", permissions FROM board_role_permissions WHERE board_id = $1"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(Role::ALL
        .into_iter()
        .map(|role| {
            let custom = changed.iter().find(|row| row.role == role);
            let permissions = match (role, custom) {
                (Role::Owner, _) => Permissions::all(),
                (_, Some(row)) => Permissions::from_slugs(&row.permissions),
                (_, None) => role.default_permissions(),
            };
            let member_count =
                members.iter().filter(|member| member.access.custom_role.is_none() && member.access.role == role).count();
            BuiltinRole { role, permissions, customized: custom.is_some(), member_count: member_count as i64 }
        })
        .collect())
}

/// The board's own roles, by name.
pub async fn custom_roles(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<CustomRole>> {
    let rows = sqlx::query!(
        r#"SELECT c.id, c.name, c.description, c.permissions,
                  (SELECT count(*) FROM board_members m
                   WHERE m.custom_role_id = c.id AND m.joined_at IS NOT NULL) AS "member_count!"
           FROM board_custom_roles c
           WHERE c.board_id = $1
           ORDER BY lower(c.name), c.id"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| CustomRole {
            id: row.id,
            name: row.name,
            description: row.description,
            permissions: Permissions::from_slugs(&row.permissions),
            member_count: row.member_count,
        })
        .collect())
}

/// What a role allows on the board: a built-in one as the board has it,
/// or one of its own. `None` for a custom role that isn't the board's.
pub async fn role_permissions(db: &PgPool, board: Uuid, role: RoleRef) -> sqlx::Result<Option<Permissions>> {
    match role {
        RoleRef::Builtin(Role::Owner) => Ok(Some(Permissions::all())),
        RoleRef::Builtin(role) => {
            let changed = sqlx::query_scalar!(
                "SELECT permissions FROM board_role_permissions WHERE board_id = $1 AND role = $2",
                board,
                role as Role,
            )
            .fetch_optional(db)
            .await?;
            Ok(Some(changed.map_or(role.default_permissions(), |slugs| Permissions::from_slugs(&slugs))))
        }
        RoleRef::Custom(id) => {
            let slugs = sqlx::query_scalar!(
                "SELECT permissions FROM board_custom_roles WHERE id = $1 AND board_id = $2",
                id,
                board,
            )
            .fetch_optional(db)
            .await?;
            Ok(slugs.map(|slugs| Permissions::from_slugs(&slugs)))
        }
    }
}

/// Changes what a built-in role allows on the board; back to its default,
/// it forgets the change. Never the owner's. False for the owner.
pub async fn set_builtin_permissions(db: &PgPool, board: Uuid, role: Role, permissions: Permissions) -> sqlx::Result<bool> {
    if role == Role::Owner {
        return Ok(false);
    }
    if permissions == role.default_permissions() {
        sqlx::query!("DELETE FROM board_role_permissions WHERE board_id = $1 AND role = $2", board, role as Role)
            .execute(db)
            .await?;
    } else {
        sqlx::query!(
            "INSERT INTO board_role_permissions (board_id, role, permissions) VALUES ($1, $2, $3)
             ON CONFLICT (board_id, role) DO UPDATE SET permissions = EXCLUDED.permissions",
            board,
            role as Role,
            &permissions.to_slugs(),
        )
        .execute(db)
        .await?;
    }
    Ok(true)
}

/// How writing a custom role went.
#[derive(Debug, PartialEq, Eq)]
pub enum RoleWrite {
    Done(Uuid),
    /// The board has a role by that name already (names are compared
    /// ignoring case).
    NameTaken,
    NotFound,
}

pub async fn custom_role_count(db: &PgPool, board: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM board_custom_roles WHERE board_id = $1"#, board)
        .fetch_one(db)
        .await
}

/// Adds one of the board's own roles. Callers validate the input.
pub async fn create_custom_role(db: &PgPool, board: Uuid, input: &CustomRoleInput) -> sqlx::Result<RoleWrite> {
    let id = sqlx::query_scalar!(
        "INSERT INTO board_custom_roles (board_id, name, description, permissions) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING RETURNING id",
        board,
        input.name,
        input.description,
        &input.permissions.to_slugs(),
    )
    .fetch_optional(db)
    .await?;
    Ok(id.map_or(RoleWrite::NameTaken, RoleWrite::Done))
}

/// Renames one of the board's roles, or changes what it allows.
pub async fn update_custom_role(db: &PgPool, board: Uuid, id: Uuid, input: &CustomRoleInput) -> sqlx::Result<RoleWrite> {
    let result = sqlx::query!(
        "UPDATE board_custom_roles SET name = $3, description = $4, permissions = $5 WHERE id = $1 AND board_id = $2",
        id,
        board,
        input.name,
        input.description,
        &input.permissions.to_slugs(),
    )
    .execute(db)
    .await;
    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(RoleWrite::Done(id)),
        Ok(_) => Ok(RoleWrite::NotFound),
        Err(sqlx::Error::Database(err)) if err.is_unique_violation() => Ok(RoleWrite::NameTaken),
        Err(err) => Err(err),
    }
}

/// Deletes one of the board's roles. Whoever had it is a viewer now, and
/// if people who join started with it, they start as viewers too.
pub async fn delete_custom_role(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    sqlx::query!(
        "UPDATE boards SET default_role = 'viewer' WHERE id = $1 AND default_custom_role_id = $2",
        board,
        id,
    )
    .execute(&mut *tx)
    .await?;
    let result = sqlx::query!("DELETE FROM board_custom_roles WHERE id = $1 AND board_id = $2", id, board)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

/// A member's built-in role now, if they're on the board: `Viewer` for
/// someone with a custom role.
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

/// Gives a member another role: a built-in one, or one of the board's own
/// (and their built-in role becomes viewer, what they're left with if
/// it's deleted). Never the owner's row, and never `owner`; callers check
/// the one asking may (`Access::can_handle`, `Access::can_grant`). False
/// if they aren't on the board, or the custom role isn't the board's.
pub async fn set_role(db: &PgPool, board: Uuid, user: Uuid, role: RoleRef) -> sqlx::Result<bool> {
    let (builtin, custom) = match role {
        RoleRef::Builtin(Role::Owner) => return Ok(false),
        RoleRef::Builtin(role) => (role, None),
        RoleRef::Custom(id) => (Role::Viewer, Some(id)),
    };
    let result = sqlx::query!(
        "UPDATE board_members SET role = $3, custom_role_id = $4
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role <> 'owner'
           AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM board_custom_roles WHERE id = $4 AND board_id = $1))",
        board,
        user,
        builtin as Role,
        custom,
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

/// What people who join start as: viewer, collaborator or editor (the
/// table's check says so too), or one of the board's own roles. False
/// otherwise, or if there's no such board.
pub async fn set_default_role(db: &PgPool, board: Uuid, role: RoleRef) -> sqlx::Result<bool> {
    let (builtin, custom) = match role {
        RoleRef::Builtin(role) if Role::DEFAULTS.contains(&role) => (role, None),
        RoleRef::Builtin(_) => return Ok(false),
        RoleRef::Custom(id) => (Role::Viewer, Some(id)),
    };
    let result = sqlx::query!(
        "UPDATE boards SET default_role = $2, default_custom_role_id = $3
         WHERE id = $1
           AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM board_custom_roles WHERE id = $3 AND board_id = $1))",
        board,
        builtin as Role,
        custom,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A new name and description. False if there's no such board. Callers
/// validate them.
pub async fn set_profile(db: &PgPool, board: Uuid, name: &str, description: &str) -> sqlx::Result<bool> {
    let result = sqlx::query!("UPDATE boards SET name = $2, description = $3 WHERE id = $1", board, name, description)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// The tile color (`None` to pick by id), theme and background. A picture
/// background needs a picture; false without one, or if there's no such
/// board.
pub async fn set_look(
    db: &PgPool,
    board: Uuid,
    color: Option<i16>,
    theme: BoardTheme,
    background: BoardBackground,
) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE boards SET color = $2, theme = $3, background = $4
         WHERE id = $1
           AND ($4 <> 'image' OR EXISTS (SELECT 1 FROM board_images WHERE board_id = $1 AND kind = 'background'))",
        board,
        color,
        theme.slug(),
        background.slug(),
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Puts up a board picture, replacing the last one, and returns its URL.
/// A new background picture becomes the background. Callers check the
/// board exists.
pub async fn save_image(db: &PgPool, board: Uuid, kind: BoardImageKind, image: &crate::server::images::Encoded) -> sqlx::Result<String> {
    let mut tx = db.begin().await?;
    let version = sqlx::query_scalar!(
        r#"INSERT INTO board_images (board_id, kind, content_type, data) VALUES ($1, $2, $3, $4)
           ON CONFLICT (board_id, kind) DO UPDATE
           SET content_type = EXCLUDED.content_type, data = EXCLUDED.data, updated_at = now()
           RETURNING (extract(epoch FROM updated_at) * 1000)::bigint AS "version!""#,
        board,
        kind.slug(),
        image.content_type,
        image.data,
    )
    .fetch_one(&mut *tx)
    .await?;
    if kind == BoardImageKind::Background {
        sqlx::query!("UPDATE boards SET background = 'image' WHERE id = $1", board).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(kind.url(board, version))
}

/// Takes a board picture down. Without its background picture, a board
/// showing it goes plain. False if there wasn't one.
pub async fn remove_image(db: &PgPool, board: Uuid, kind: BoardImageKind) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let result = sqlx::query!("DELETE FROM board_images WHERE board_id = $1 AND kind = $2", board, kind.slug())
        .execute(&mut *tx)
        .await?;
    if kind == BoardImageKind::Background {
        sqlx::query!("UPDATE boards SET background = 'none' WHERE id = $1 AND background = 'image'", board)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

pub struct BoardImage {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// A board picture, to serve.
pub async fn image(db: &PgPool, board: Uuid, kind: BoardImageKind) -> sqlx::Result<Option<BoardImage>> {
    sqlx::query_as!(
        BoardImage,
        "SELECT content_type, data FROM board_images WHERE board_id = $1 AND kind = $2",
        board,
        kind.slug(),
    )
    .fetch_optional(db)
    .await
}

/// Who can see the board and how people get on it. False if there's no
/// such board.
pub async fn set_access(db: &PgPool, board: Uuid, visibility: Visibility, policy: JoinPolicy) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE boards SET visibility = $2, join_policy = $3 WHERE id = $1",
        board,
        visibility.slug(),
        policy.slug(),
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// How people get on the board, private boards counting as invite only;
/// `None` if there's no such board.
pub async fn join_policy(db: &PgPool, board: Uuid) -> sqlx::Result<Option<JoinPolicy>> {
    let row = sqlx::query!("SELECT visibility, join_policy FROM boards WHERE id = $1", board).fetch_optional(db).await?;
    Ok(row.map(|row| JoinPolicy::from_slug(&row.join_policy).effective(Visibility::from_slug(&row.visibility))))
}

/// Whether the board is public; `None` if there's no such board.
pub async fn is_public(db: &PgPool, board: Uuid) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar!(r#"SELECT visibility = 'public' AS "public!" FROM boards WHERE id = $1"#, board).fetch_optional(db).await
}

/// `user` joins a board anyone can join, at once, in its default role.
/// False if it isn't one, or they asked before and were turned down.
pub async fn join_open(db: &PgPool, board: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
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
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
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
            author: PublicUser { id: row.author_id, username: row.username, avatar_url: row.avatar_url },
            open: row.open,
            mine: row.mine,
            created_at: row.created_at,
        })
        .collect())
}

/// Takes the board off a post about it; the post stays. False if it
/// wasn't about the board.
pub async fn unlink_post(db: &PgPool, board: Uuid, post: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!("UPDATE posts SET board_id = NULL WHERE id = $1 AND board_id = $2", post, board)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Deletes the board, with everything in it, if `owner` owns it. Posts
/// about it stay, without it.
pub async fn delete(db: &PgPool, board: Uuid, owner: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!("DELETE FROM boards WHERE id = $1 AND owner_id = $2", board, owner).execute(db).await?;
    Ok(result.rows_affected() == 1)
}

/// Whether MCP clients may work in the board; `None` if there's no such
/// board.
pub async fn mcp_enabled(db: &PgPool, board: Uuid) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar!("SELECT mcp_enabled FROM boards WHERE id = $1", board).fetch_optional(db).await
}

/// Turns MCP on or off for the board. False if there's no such board.
pub async fn set_mcp_enabled(db: &PgPool, board: Uuid, enabled: bool) -> sqlx::Result<bool> {
    let result = sqlx::query!("UPDATE boards SET mcp_enabled = $2 WHERE id = $1", board, enabled).execute(db).await?;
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
        r#"SELECT b.id, b.name, b.color, b.visibility, b.join_policy,
                  b.owner_id = $1 AS "owner!", m.last_visited_at, m.joined_at AS "joined_at!",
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
    let boards = rows
        .into_iter()
        .map(|row| BoardSummary {
            id: row.id,
            name: row.name,
            image_url: row.icon_version.map(|version| BoardImageKind::Icon.url(row.id, version)),
            color: row.color,
            join_policy: JoinPolicy::from_slug(&row.join_policy).effective(Visibility::from_slug(&row.visibility)),
            member_count: row.member_count,
            membership: if row.owner { Membership::Owner } else { Membership::Member },
            pending_count: row.pending_count,
            manages: row.manages,
            can_post: row.can_post,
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
