//! Boards: start one, see one, ask to join, and (for those whose role
//! allows) let people in, say what each member may do, and define the
//! board's roles (`models::permission`). A post can link
//! a board of yours (`posts::create_post`), so people can ask to join from
//! it. What's inside a board is in `channels`, `spaces`, `work_items`,
//! `pages` and `study`, for members only (`ensure_member`), each checking
//! the member's role (`ensure_can`).

use dioxus::{fullstack::FileStream, prelude::*};
use uuid::Uuid;

use crate::models::{
    board::{
        Board, BoardBackground, BoardNav, BoardPost, BoardSettings, BoardTheme, CustomRoleInput, JoinPolicy, Membership, MyBoards,
        Permissions, Role, RoleRef, Visibility,
    },
    inbox::Invited,
};

#[cfg(feature = "server")]
use crate::{
    api::safety::ensure_not_blocked,
    models::{
        board::{Access, BoardImageKind, CustomRole, Permission, TILE_COLORS, validate_description, validate_name},
        post::POST_IMAGE_MAX_BYTES,
        inbox::NoticeKind,
    },
};
#[cfg(feature = "server")]
use crate::server::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// The boards you're on; `None` when signed out.
#[get("/api/boards/mine", user: MaybeUser, state: Extension<AppState>)]
pub async fn my_boards() -> Result<Option<MyBoards>, HttpError> {
    match user.0 {
        Some(user) => db::boards::mine(&state.db, user.id).await.or_internal().map(Some),
        None => Ok(None),
    }
}

/// Starts a board with you as its owner, and returns its id.
#[post("/api/boards", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_board(name: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    let name = name.trim();
    validate_name(name).map_err(bad_request)?;
    db::boards::create(&state.db, user.0.id, name).await.or_internal()
}

/// A board's page. For a member, opening it also makes it the board the
/// Boards switch (and `/`) goes back to.
#[get("/api/boards/{id}", user: MaybeUser, state: Extension<AppState>)]
pub async fn get_board(id: Uuid) -> Result<Board, HttpError> {
    let viewer = user.0.map(|u| u.id);
    let board = db::boards::find(&state.db, viewer, id).await.or_internal()?.or_not_found("no such board")?;
    if let Some(viewer) = viewer
        && board.membership.is_member()
    {
        db::boards::visit(&state.db, id, viewer).await.or_internal()?;
    }
    Ok(board)
}

/// A board as its page would show it, without counting as opening it: for
/// a post's board, shown with the post.
#[get("/api/boards/{id}/preview", user: MaybeUser, state: Extension<AppState>)]
pub async fn board_preview(id: Uuid) -> Result<Board, HttpError> {
    let viewer = user.0.map(|u| u.id);
    db::boards::find(&state.db, viewer, id).await.or_internal()?.or_not_found("no such board")
}

/// Asks to be let in, and returns where you stand now; whoever lets people
/// in finds it in their inbox. On a board anyone can join, you're in at
/// once; on an invite-only (or private) one, only an invite gets you in.
/// Already on it, or already asked, it changes nothing. Invited, it takes
/// the invite up instead.
#[post("/api/boards/{id}/join", user: CurrentUser, state: Extension<AppState>)]
pub async fn join_board(id: Uuid) -> Result<Membership, HttpError> {
    user.require_verified()?;
    let membership = db::boards::membership(&state.db, id, user.0.id).await.or_internal()?;
    match membership.or_not_found("no such board")? {
        Membership::None => {
            let blocked = db::blocks::with_board_owner(&state.db, id, user.0.id).await.or_internal()?;
            (!blocked).or_forbidden("you can't join this board")?;
            if let Some(inviter) = db::boards::accept_invite(&state.db, id, user.0.id).await.or_internal()? {
                joined(&state, id, user.0.id, inviter).await?;
                return Ok(Membership::Member);
            }
            let policy = db::boards::join_policy(&state.db, id).await.or_internal()?.or_not_found("no such board")?;
            match policy {
                JoinPolicy::Invite => return Err(HttpError::new(StatusCode::FORBIDDEN, "this board is invite only")),
                JoinPolicy::Open => {
                    db::boards::join_open(&state.db, id, user.0.id).await.or_internal()?.or_forbidden("you can't join this board")?;
                    joined(&state, id, user.0.id, None).await?;
                    return Ok(Membership::Member);
                }
                JoinPolicy::Request => {}
            }
            if db::boards::request(&state.db, id, user.0.id).await.or_internal()? {
                db::inbox::notify_managers(&state.db, id, NoticeKind::JoinRequest, user.0.id).await.or_internal()?;
            }
            Ok(Membership::Requested)
        }
        already => Ok(already),
    }
}

/// Takes back your request to join, or leaves. Owners can't leave.
#[post("/api/boards/{id}/leave", user: CurrentUser, state: Extension<AppState>)]
pub async fn leave_board(id: Uuid) -> Result<Membership, HttpError> {
    let membership = db::boards::membership(&state.db, id, user.0.id).await.or_internal()?;
    (membership.or_not_found("no such board")? != Membership::Owner).or_bad_request("you own this board")?;
    db::boards::withdraw(&state.db, id, user.0.id).await.or_internal()?;
    db::inbox::forget_request(&state.db, id, user.0.id).await.or_internal()?;
    Ok(Membership::None)
}

/// The owner or an admin asks `member` onto the board; they find it in
/// their inbox. If they'd asked to join already, they're let in instead.
#[post("/api/boards/{id}/invite", user: CurrentUser, state: Extension<AppState>)]
pub async fn invite_to_board(id: Uuid, member: Uuid) -> Result<Invited, HttpError> {
    user.require_verified()?;
    (member != user.0.id).or_bad_request("that's you")?;
    let exists = db::users::find_by_id(&state.db, member).await.or_internal()?.is_some();
    exists.or_not_found("no such user")?;
    ensure_not_blocked(&state, user.0.id, member).await?;
    ensure_can(&state, id, user.0.id, Permission::Invite).await?;
    let invited = db::boards::invite(&state.db, id, user.0.id, member).await.or_internal()?;
    let invited = invited.or_not_found("no such board of yours")?;
    if invited == Invited::Sent {
        db::inbox::notify(&state.db, &[member], NoticeKind::BoardInvite, id, user.0.id, None).await.or_internal()?;
    }
    Ok(invited)
}

/// Takes up an invite onto the board: you're on it.
#[post("/api/boards/{id}/invite/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_invite(id: Uuid) -> Result<(), HttpError> {
    let inviter = db::boards::accept_invite(&state.db, id, user.0.id).await.or_internal()?;
    let inviter = inviter.or_not_found("no invite onto that board")?;
    joined(&state, id, user.0.id, inviter).await
}

/// Turns an invite down. They aren't told.
#[post("/api/boards/{id}/invite/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_invite(id: Uuid) -> Result<(), HttpError> {
    let declined = db::boards::decline_invite(&state.db, id, user.0.id).await.or_internal()?;
    declined.or_not_found("no invite onto that board")
}

/// Tells the board's owner `member` joined, and whoever invited them if
/// that was someone else.
#[cfg(feature = "server")]
async fn joined(state: &AppState, board: Uuid, member: Uuid, inviter: Option<Uuid>) -> Result<(), HttpError> {
    db::inbox::notify_owner(&state.db, board, NoticeKind::MemberJoined, member).await.or_internal()?;
    let owner = db::boards::owner(&state.db, board).await.or_internal()?;
    if let Some(inviter) = inviter.filter(|inviter| Some(*inviter) != owner && *inviter != member) {
        db::inbox::notify(&state.db, &[inviter], NoticeKind::MemberJoined, board, member, None).await.or_internal()?;
    }
    Ok(())
}

/// Lets `member` in, in the board's default role.
#[post("/api/boards/{id}/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_member(id: Uuid, member: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Invite).await?;
    let accepted = db::boards::accept(&state.db, id, user.0.id, member).await.or_internal()?;
    accepted.or_not_found("no request to join this board from them")
}

/// Turns `member` down. They aren't told.
#[post("/api/boards/{id}/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_member(id: Uuid, member: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Invite).await?;
    let declined = db::boards::decline(&state.db, id, user.0.id, member).await.or_internal()?;
    declined.or_not_found("no request to join this board from them")
}

/// Who's on the board in what role, the roles, and what people who join
/// start as, for its settings page: for anyone whose role has something
/// to do there (`Access::sees_settings`).
#[get("/api/boards/{id}/settings", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_settings(id: Uuid) -> Result<BoardSettings, HttpError> {
    let mine = ensure_member(&state, id, user.0.id).await?;
    mine.sees_settings().or_forbidden("your role here has nothing to change in the board's settings")?;
    db::boards::settings(&state.db, id).await.or_internal()?.or_not_found("no such board")
}

/// Gives a member another role, built in or the board's own. You change
/// only those who hold less than you, and give only roles allowing less
/// than yours, so only the owner makes or unmakes admins
/// (`Access::can_handle`, `Access::can_grant`).
#[post("/api/boards/{id}/members/{member}/role", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_member_role(id: Uuid, member: Uuid, role: RoleRef) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Members).await?;
    (member != user.0.id).or_bad_request("you can't change your own role")?;
    (role != RoleRef::Builtin(Role::Owner)).or_bad_request("the owner stays the owner")?;
    let theirs = db::boards::member_access(&state.db, id, member).await.or_internal()?;
    let theirs = theirs.or_not_found("they aren't on this board")?;
    mine.can_handle(&theirs).or_forbidden(refusal(&theirs))?;
    let allows = db::boards::role_permissions(&state.db, id, role).await.or_internal()?;
    let allows = allows.or_not_found("no such role on this board")?;
    mine.can_grant(Permission::Members, allows).or_forbidden("you can only give roles that allow less than yours")?;
    let changed = db::boards::set_role(&state.db, id, member, role).await.or_internal()?;
    changed.or_not_found("they aren't on this board")?;
    tracing::info!(board = %id, member = %member, role = %role.value(), "changed a member's role");
    Ok(())
}

/// Why you can't change `theirs`.
#[cfg(feature = "server")]
fn refusal(theirs: &Access) -> &'static str {
    match theirs.is_owner() {
        true => "the owner stays the owner",
        false => "you can only change members whose role allows less than yours",
    }
}

/// Takes a member off the board: anyone who holds less than you
/// (`Access::can_handle`); for the owner, anyone but themselves.
#[post("/api/boards/{id}/members/{member}/remove", user: CurrentUser, state: Extension<AppState>)]
pub async fn remove_member(id: Uuid, member: Uuid) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Members).await?;
    (member != user.0.id).or_bad_request("to leave, use Leave board")?;
    let theirs = db::boards::member_access(&state.db, id, member).await.or_internal()?;
    let theirs = theirs.or_not_found("they aren't on this board")?;
    mine.can_handle(&theirs).or_forbidden(refusal(&theirs))?;
    let removed = db::boards::remove(&state.db, id, member).await.or_internal()?;
    removed.or_not_found("they aren't on this board")?;
    db::channels::leave_board_voice(&state.db, id, member).await.or_internal()?;
    Ok(())
}

/// What people who join start as: viewer, collaborator, editor, or one of
/// the board's own roles that allows less than yours.
#[post("/api/boards/{id}/default-role", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_default_role(id: Uuid, role: RoleRef) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Members).await?;
    if let RoleRef::Builtin(role) = role {
        Role::DEFAULTS.contains(&role).or_bad_request("people who join can start as a viewer, collaborator or editor, or one of the board's own roles")?;
    }
    let allows = db::boards::role_permissions(&state.db, id, role).await.or_internal()?;
    let allows = allows.or_not_found("no such role on this board")?;
    mine.can_grant(Permission::Members, allows).or_forbidden("people who join can only start with a role allowing less than yours")?;
    let set = db::boards::set_default_role(&state.db, id, role).await.or_internal()?;
    set.or_not_found("no such board")
}

/// Changes what a built-in role allows on this board (not the owner's).
/// Only roles allowing less than yours, and only to less than yours.
#[post("/api/boards/{id}/roles/builtin", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_builtin_role_permissions(id: Uuid, role: Role, permissions: Permissions) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Roles).await?;
    (role != Role::Owner).or_bad_request("the owner can always do everything")?;
    let before = db::boards::role_permissions(&state.db, id, RoleRef::Builtin(role)).await.or_internal()?;
    let before = before.or_not_found("no such board")?;
    (mine.can_grant(Permission::Roles, before) && mine.can_grant(Permission::Roles, permissions))
        .or_forbidden("you can only change roles that allow less than yours, and only to less than yours")?;
    db::boards::set_builtin_permissions(&state.db, id, role, permissions).await.or_internal()?;
    tracing::info!(board = %id, role = role.slug(), "changed what a built-in role allows");
    Ok(())
}

/// Adds one of the board's own roles, allowing less than yours.
#[post("/api/boards/{id}/roles", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_custom_role(id: Uuid, mut input: CustomRoleInput) -> Result<Uuid, HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Roles).await?;
    input.normalize();
    input.validate().map_err(bad_request)?;
    mine.can_grant(Permission::Roles, input.permissions).or_forbidden("a role you make can only allow less than yours")?;
    let count = db::boards::custom_role_count(&state.db, id).await.or_internal()?;
    (count < CustomRole::MAX_PER_BOARD).or_bad_request("that's as many roles as a board can have")?;
    role_written(db::boards::create_custom_role(&state.db, id, &input).await.or_internal()?)
}

/// Renames one of the board's roles or changes what it allows: only one
/// allowing less than yours, and only to less than yours.
#[post("/api/boards/{id}/roles/{role}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_custom_role(id: Uuid, role: Uuid, mut input: CustomRoleInput) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Roles).await?;
    input.normalize();
    input.validate().map_err(bad_request)?;
    let before = db::boards::role_permissions(&state.db, id, RoleRef::Custom(role)).await.or_internal()?;
    let before = before.or_not_found("no such role on this board")?;
    (mine.can_grant(Permission::Roles, before) && mine.can_grant(Permission::Roles, input.permissions))
        .or_forbidden("you can only change roles that allow less than yours, and only to less than yours")?;
    role_written(db::boards::update_custom_role(&state.db, id, role, &input).await.or_internal()?).map(|_| ())
}

/// Deletes one of the board's roles; whoever had it becomes a viewer.
#[post("/api/boards/{id}/roles/{role}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_custom_role(id: Uuid, role: Uuid) -> Result<(), HttpError> {
    let mine = ensure_can(&state, id, user.0.id, Permission::Roles).await?;
    let before = db::boards::role_permissions(&state.db, id, RoleRef::Custom(role)).await.or_internal()?;
    let before = before.or_not_found("no such role on this board")?;
    mine.can_grant(Permission::Roles, before).or_forbidden("you can only delete roles that allow less than yours")?;
    let deleted = db::boards::delete_custom_role(&state.db, id, role).await.or_internal()?;
    deleted.or_not_found("no such role on this board")
}

#[cfg(feature = "server")]
fn role_written(written: db::boards::RoleWrite) -> Result<Uuid, HttpError> {
    match written {
        db::boards::RoleWrite::Done(id) => Ok(id),
        db::boards::RoleWrite::NameTaken => Err(bad_request("the board has a role by that name already".into())),
        db::boards::RoleWrite::NotFound => Err(HttpError::new(StatusCode::NOT_FOUND, "no such role on this board")),
    }
}

/// A new name and description.
#[post("/api/boards/{id}/profile", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_board_profile(id: Uuid, name: String, description: String) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Customize).await?;
    let (name, description) = (name.trim(), description.trim());
    validate_name(name).map_err(bad_request)?;
    validate_description(description).map_err(bad_request)?;
    let set = db::boards::set_profile(&state.db, id, name, description).await.or_internal()?;
    set.or_not_found("no such board")
}

/// The tile color (`None` picks one by the board's id), the accent theme,
/// and what's behind the panes.
#[post("/api/boards/{id}/look", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_board_look(id: Uuid, color: Option<i16>, theme: BoardTheme, background: BoardBackground) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Customize).await?;
    if let Some(color) = color {
        (0..TILE_COLORS).contains(&color).or_bad_request("no such color")?;
    }
    let set = db::boards::set_look(&state.db, id, color, theme, background).await.or_internal()?;
    set.or_bad_request("upload a background picture first")
}

/// Uploads the board's picture (`icon`, shown in place of its initials) or
/// background picture (`background`, which becomes the background), and
/// returns its URL. The server redraws it (see `server::images`).
#[post("/api/boards/{id}/images/{kind}", user: CurrentUser, state: Extension<AppState>)]
pub async fn upload_board_image(id: Uuid, kind: String, file: FileStream) -> Result<String, HttpError> {
    use crate::server::images::{self, Fit, ImageError};

    user.require_verified()?;
    ensure_can(&state, id, user.0.id, Permission::Customize).await?;
    let kind = BoardImageKind::from_slug(&kind).or_not_found("no such picture")?;
    let upload = crate::api::posts::read_upload(file, POST_IMAGE_MAX_BYTES).await?;
    (!upload.is_empty()).or_bad_request("pick a picture first")?;
    let fit = match kind {
        BoardImageKind::Icon => Fit::Square(256),
        BoardImageKind::Background => Fit::Within(1920),
    };
    let image = images::process(upload, fit).await.map_err(|err| match err {
        ImageError::NotAnImage => bad_request("that doesn't look like a picture; try a JPEG, PNG, WebP or GIF".into()),
        ImageError::Internal => HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
    })?;
    let url = db::boards::save_image(&state.db, id, kind, &image).await.or_internal()?;
    tracing::info!(board = %id, kind = kind.slug(), bytes = image.data.len(), "board picture uploaded");
    Ok(url)
}

/// Takes the board's picture or background picture down.
#[post("/api/boards/{id}/images/{kind}/remove", user: CurrentUser, state: Extension<AppState>)]
pub async fn remove_board_image(id: Uuid, kind: String) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Customize).await?;
    let kind = BoardImageKind::from_slug(&kind).or_not_found("no such picture")?;
    db::boards::remove_image(&state.db, id, kind).await.or_internal()?;
    Ok(())
}

/// Who can see the board, and how people get on it.
#[post("/api/boards/{id}/access", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_board_access(id: Uuid, visibility: Visibility, join_policy: JoinPolicy) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Settings).await?;
    let set = db::boards::set_access(&state.db, id, visibility, join_policy).await.or_internal()?;
    set.or_not_found("no such board")?;
    tracing::info!(board = %id, visibility = visibility.slug(), join = join_policy.slug(), "changed who can find and join a board");
    Ok(())
}

/// The posts about the board, open and closed, for its settings.
#[get("/api/boards/{id}/posts", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_posts(id: Uuid) -> Result<Vec<BoardPost>, HttpError> {
    let mine = ensure_member(&state, id, user.0.id).await?;
    (mine.can(Permission::Settings) || mine.can(Permission::Post)).or_forbidden(Permission::Settings.refusal())?;
    db::boards::posts_about(&state.db, id, user.0.id).await.or_internal()
}

/// Takes the board off a post about it. The post stays up, without it.
#[post("/api/boards/{id}/posts/{post}/unlink", user: CurrentUser, state: Extension<AppState>)]
pub async fn unlink_board_post(id: Uuid, post: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Settings).await?;
    let unlinked = db::boards::unlink_post(&state.db, id, post).await.or_internal()?;
    unlinked.or_not_found("that post isn't about this board")
}

/// Deletes the board for good, with everything in it. The owner only, who
/// types its name to be sure.
#[post("/api/boards/{id}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_board(id: Uuid, confirm_name: String) -> Result<(), HttpError> {
    let mine = ensure_member(&state, id, user.0.id).await?;
    mine.is_owner().or_forbidden("only the board's owner can delete it")?;
    let board = db::boards::find(&state.db, Some(user.0.id), id).await.or_internal()?.or_not_found("no such board")?;
    (confirm_name.trim() == board.name).or_bad_request("type the board's name exactly to delete it")?;
    let deleted = db::boards::delete(&state.db, id, user.0.id).await.or_internal()?;
    deleted.or_not_found("no such board of yours")?;
    tracing::info!(board = %id, owner = %user.0.id, "deleted a board");
    Ok(())
}

/// Whether the overview shows the next few meetings.
#[post("/api/boards/{id}/show-meetings", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_show_meetings(id: Uuid, show: bool) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Customize).await?;
    let set = db::boards::set_show_meetings(&state.db, id, show).await.or_internal()?;
    set.or_not_found("no such board")
}

/// Lets MCP clients work in the board, or stops them (docs/guides/mcp.md).
/// Off for new boards.
#[post("/api/boards/{id}/mcp", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_mcp_enabled(id: Uuid, enabled: bool) -> Result<(), HttpError> {
    ensure_can(&state, id, user.0.id, Permission::Settings).await?;
    let set = db::boards::set_mcp_enabled(&state.db, id, enabled).await.or_internal()?;
    set.or_not_found("no such board")
}

/// What goes down the side of a board (channels, who's in voice, spaces
/// and their pages) and who's active along its top. The board's open while it's being fetched
/// (the browser refetches it every few seconds), so it also counts you as
/// active.
#[get("/api/boards/{id}/nav", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_nav(id: Uuid) -> Result<BoardNav, HttpError> {
    ensure_member(&state, id, user.0.id).await?;
    db::boards::seen(&state.db, id, user.0.id).await.or_internal()?;
    Ok(BoardNav {
        channels: db::channels::list(&state.db, id).await.or_internal()?,
        voice: db::channels::voice_members(&state.db, id).await.or_internal()?,
        spaces: db::spaces::list(&state.db, id, user.0.id).await.or_internal()?,
        pages: db::pages::list(&state.db, id, user.0.id).await.or_internal()?,
        active: db::boards::active(&state.db, id).await.or_internal()?,
    })
}

/// 404 if there's no such board, 403 unless `user` is on it. Everything
/// inside a board goes through this (or `ensure_can`) first; returns their
/// role and what it allows.
#[cfg(feature = "server")]
pub(crate) async fn ensure_member(state: &AppState, board: Uuid, user: Uuid) -> Result<Access, HttpError> {
    let access = db::boards::access(&state.db, board, user).await.or_internal()?;
    let (_, access) = access.or_not_found("no such board")?;
    access.or_forbidden("only the board's members can see inside it")
}

/// `ensure_member`, and 403 unless their role allows `permission`.
#[cfg(feature = "server")]
pub(crate) async fn ensure_can(state: &AppState, board: Uuid, user: Uuid, permission: Permission) -> Result<Access, HttpError> {
    let access = ensure_member(state, board, user).await?;
    access.can(permission).or_forbidden(permission.refusal())?;
    Ok(access)
}

/// For anything inside a space (`thing`): `ensure_member`, then 404 if the
/// space is someone else's private one, as if it weren't there. In their
/// own private space a member may do anything; elsewhere, 403 unless their
/// role allows `permission` (`None` for just looking).
#[cfg(feature = "server")]
pub(crate) async fn ensure_in(
    state: &AppState,
    board: Uuid,
    user: Uuid,
    thing: db::spaces::Holder,
    permission: Option<Permission>,
) -> Result<Access, HttpError> {
    let access = ensure_member(state, board, user).await?;
    match db::spaces::private_to(&state.db, board, thing).await.or_internal()? {
        Some(owner) if owner == user => {}
        Some(_) => return HttpError::not_found("not found, or it's in someone's private space"),
        None => {
            if let Some(permission) = permission {
                access.can(permission).or_forbidden(permission.refusal())?;
            }
        }
    }
    Ok(access)
}
