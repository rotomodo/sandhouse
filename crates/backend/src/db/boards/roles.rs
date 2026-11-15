//! Roles: the built-in ones as a board has them, a board's own, who has
//! which, and what people who join start as.

use sqlx::{PgPool, types::Uuid};

use crate::db::Affects;
use models::board::{BoardMember, BuiltinRole, CustomRole, CustomRoleInput, Permissions, Role, RoleRef};

/// Every built-in role as the board has it, least to most.
pub(super) async fn builtin_roles(db: &PgPool, board: Uuid, members: &[BoardMember]) -> sqlx::Result<Vec<BuiltinRole>> {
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
            let member_count = members
                .iter()
                .filter(|member| member.access.custom_role.is_none() && member.access.role == role)
                .count();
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
pub async fn set_builtin_permissions(
    db: &PgPool,
    board: Uuid,
    role: Role,
    permissions: Permissions,
) -> sqlx::Result<bool> {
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
pub async fn update_custom_role(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    input: &CustomRoleInput,
) -> sqlx::Result<RoleWrite> {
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
    sqlx::query!("UPDATE boards SET default_role = 'viewer' WHERE id = $1 AND default_custom_role_id = $2", board, id,)
        .execute(&mut *tx)
        .await?;
    let deleted =
        sqlx::query!("DELETE FROM board_custom_roles WHERE id = $1 AND board_id = $2", id, board).one(&mut *tx).await?;
    tx.commit().await?;
    Ok(deleted)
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
    sqlx::query!(
        "UPDATE board_members SET role = $3, custom_role_id = $4
         WHERE board_id = $1 AND user_id = $2 AND joined_at IS NOT NULL AND role <> 'owner'
           AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM board_custom_roles WHERE id = $4 AND board_id = $1))",
        board,
        user,
        builtin as Role,
        custom,
    )
    .one(db)
    .await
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
    sqlx::query!(
        "UPDATE boards SET default_role = $2, default_custom_role_id = $3
         WHERE id = $1
           AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM board_custom_roles WHERE id = $3 AND board_id = $1))",
        board,
        builtin as Role,
        custom,
    )
    .one(db)
    .await
}
