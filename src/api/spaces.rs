//! A board's project spaces: add one, rename it or change its icon, put
//! them in order, make a wiki public, and trash, restore or delete one.
//! Adding and changing take `Permission::Spaces`; the trash, `Delete`;
//! publishing, `Publish`. What's in each is in `pages`, `work_items` and
//! `study`; the list comes with the side panel (`boards::board_nav`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::space::{PublicWiki, Space, SpaceKind, TrashedSpace};

#[cfg(feature = "server")]
use crate::{
    api::boards::ensure_can,
    models::{board::Permission, space::clean_emoji},
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Adds a space after the others, and returns it. With no title, it's
/// named after its kind (`SpaceKind::default_title`).
#[post("/api/boards/{board}/spaces", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_space(board: Uuid, kind: SpaceKind, title: String, emoji: Option<String>) -> Result<Space, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Spaces).await?;
    let title = match title.trim() {
        "" => kind.default_title(&db::spaces::list(&state.db, board).await.or_internal()?),
        typed => typed.to_owned(),
    };
    let (title, emoji) = checked(&title, emoji)?;
    db::spaces::create(&state.db, board, kind, &title, emoji.as_deref(), user.0.id).await.or_internal()
}

/// A new title, and an emoji or (`None`) the kind's icon.
#[post("/api/boards/{board}/spaces/{space}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_space(board: Uuid, space: Uuid, title: String, emoji: Option<String>) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Spaces).await?;
    let (title, emoji) = checked(&title, emoji)?;
    let updated = db::spaces::update(&state.db, board, space, &title, emoji.as_deref()).await.or_internal()?;
    updated.or_not_found("no such space, or it's in the trash")
}

/// Moves a space just before space `before`, or last.
#[post("/api/boards/{board}/spaces/{space}/move", user: CurrentUser, state: Extension<AppState>)]
pub async fn move_space(board: Uuid, space: Uuid, before: Option<Uuid>) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Spaces).await?;
    let moved = db::spaces::place(&state.db, board, space, before).await.or_internal()?;
    moved.or_not_found("no such space, or it's in the trash")
}

/// Makes a wiki readable by anyone with the link (`/w/<space>`), or members
/// only again.
#[post("/api/boards/{board}/spaces/{space}/public", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_space_public(board: Uuid, space: Uuid, public: bool) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Publish).await?;
    let set = db::spaces::set_public(&state.db, board, space, public).await.or_internal()?;
    set.or_not_found("no such wiki, or it's in the trash")?;
    tracing::info!(board = %board, space = %space, public, "changed who can read a wiki");
    Ok(())
}

/// Moves a space, with everything in it, to the trash.
#[post("/api/boards/{board}/spaces/{space}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let trashed = db::spaces::trash(&state.db, board, space, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such space, or it's in the trash already")
}

/// The spaces in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/spaces-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_spaces(board: Uuid) -> Result<Vec<TrashedSpace>, HttpError> {
    crate::api::boards::ensure_member(&state, board, user.0.id).await?;
    db::spaces::trashed(&state.db, board).await.or_internal()
}

#[post("/api/boards/{board}/spaces/{space}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let restored = db::spaces::restore(&state.db, board, space).await.or_internal()?;
    restored.or_not_found("no such space in the trash")
}

/// Deletes a space in the trash for good, with everything in it.
#[post("/api/boards/{board}/spaces/{space}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Delete).await?;
    let deleted = db::spaces::delete(&state.db, board, space).await.or_internal()?;
    deleted.or_not_found("no such space in the trash")
}

/// A public wiki and its pages, for anyone, signed in or not. 404 for one
/// that isn't public, just as for one that doesn't exist.
#[get("/api/wikis/{space}", state: Extension<AppState>)]
pub async fn public_wiki(space: Uuid) -> Result<PublicWiki, HttpError> {
    db::spaces::public_wiki(&state.db, space).await.or_internal()?.or_not_found("no such wiki")
}

/// The title, trimmed and checked, and the emoji, cleaned (`None` when
/// empty).
#[cfg(feature = "server")]
fn checked(title: &str, emoji: Option<String>) -> Result<(String, Option<String>), HttpError> {
    let title = title.trim().to_owned();
    Space::validate_title(&title).map_err(bad_request)?;
    let emoji = match emoji.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(emoji) => Some(clean_emoji(emoji).map_err(bad_request)?),
    };
    Ok((title, emoji))
}
