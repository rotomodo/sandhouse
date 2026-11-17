//! A board's project spaces: add one, rename it or change its icon, put
//! them in order, change who sees it (`Visibility`: private, chosen
//! members, the board, public), and trash, restore or delete one. Adding
//! and changing take `Permission::Spaces`; the trash, `Delete`;
//! publishing, `Publish`.
//!
//! A private space is its creator's alone (`Space::private`): any member
//! can add one, and does what they like with it whatever their role;
//! nobody else sees it (`boards::ensure_in`). A members-only one is its
//! members' (`Space::members`), who do what their roles allow in it.
//! What's in each is in `pages`, `work_items` and
//! `study`; the list comes with the side panel (`boards::board_nav`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::space::{PublicWiki, Space, SpaceKind, TrashedSpace, Visibility};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use models::board::Permission;

/// Adds a space after the others, and returns it. With no title, it's
/// named after its kind (`SpaceKind::default_title`). Any member can add a
/// `private` one, just for them.
#[post("/api/boards/{board}/spaces", user: BoardUser, state: Extension<AppState>)]
pub async fn create_space(
    board: Uuid,
    kind: SpaceKind,
    title: String,
    emoji: Option<String>,
    private: bool,
) -> Result<Space, HttpError> {
    Ok(actions::spaces::create(&Actor::app(&state, &user), board, kind, &title, emoji, private).await?)
}

/// `create_space`, seen by `to` from the start, all in one go: for the
/// space dialog, which once made it and then changed who sees it.
#[post("/api/boards/{board}/spaces-new", user: BoardUser, state: Extension<AppState>)]
pub async fn create_space_as(
    board: Uuid,
    kind: SpaceKind,
    title: String,
    emoji: Option<String>,
    to: Visibility,
) -> Result<Space, HttpError> {
    Ok(actions::spaces::create_as(&Actor::app(&state, &user), board, kind, &title, emoji, to).await?)
}

/// The space dialog's Save: a new title and emoji and who sees it, all or
/// nothing (`update_space` and `set_space_visibility` in one). Returns who
/// sees it now.
#[post("/api/boards/{board}/spaces/{space}/save", user: BoardUser, state: Extension<AppState>)]
pub async fn save_space(
    board: Uuid,
    space: Uuid,
    title: String,
    emoji: Option<String>,
    to: Visibility,
) -> Result<Visibility, HttpError> {
    Ok(actions::spaces::save(&Actor::app(&state, &user), board, space, &title, emoji, to).await?)
}

/// A new title, and an emoji or (`None`) the kind's icon.
#[post("/api/boards/{board}/spaces/{space}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_space(board: Uuid, space: Uuid, title: String, emoji: Option<String>) -> Result<(), HttpError> {
    Ok(actions::spaces::update(&Actor::app(&state, &user), board, space, &title, emoji).await?)
}

/// Makes `page` the wiki's home page, where it opens, or (`None`) leaves
/// it to open on its first page.
#[post("/api/boards/{board}/spaces/{space}/home", user: BoardUser, state: Extension<AppState>)]
pub async fn set_wiki_home(board: Uuid, space: Uuid, page: Option<Uuid>) -> Result<(), HttpError> {
    Ok(actions::spaces::set_home(&Actor::app(&state, &user), board, space, page).await?)
}

/// Moves a space just before space `before`, or last.
#[post("/api/boards/{board}/spaces/{space}/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_space(board: Uuid, space: Uuid, before: Option<Uuid>) -> Result<(), HttpError> {
    Ok(actions::spaces::place(&Actor::app(&state, &user), board, space, before).await?)
}

/// Changes who sees a space: only you (who added it), chosen members
/// (you among them), the whole board, or anyone with the link (a wiki,
/// diagram, slides or study space: `/w/<space>`, and each thing in it at
/// its own address). Returns it as set. The rules are
/// `actions::spaces::set_visibility`'s.
#[post("/api/boards/{board}/spaces/{space}/visibility", user: BoardUser, state: Extension<AppState>)]
pub async fn set_space_visibility(board: Uuid, space: Uuid, to: Visibility) -> Result<Visibility, HttpError> {
    Ok(actions::spaces::set_visibility(&Actor::app(&state, &user), board, space, to).await?)
}

/// Public or the board's: `set_space_visibility`, as the apps before it
/// asked.
#[post("/api/boards/{board}/spaces/{space}/public", user: BoardUser, state: Extension<AppState>)]
pub async fn set_space_public(board: Uuid, space: Uuid, public: bool) -> Result<(), HttpError> {
    let to = if public { Visibility::Public } else { Visibility::Board };
    actions::spaces::set_visibility(&Actor::app(&state, &user), board, space, to).await?;
    Ok(())
}

/// Private or the board's: `set_space_visibility`, as the apps before it
/// asked.
#[post("/api/boards/{board}/spaces/{space}/private", user: BoardUser, state: Extension<AppState>)]
pub async fn set_space_private(board: Uuid, space: Uuid, private: bool) -> Result<(), HttpError> {
    let to = if private { Visibility::Private } else { Visibility::Board };
    actions::spaces::set_visibility(&Actor::app(&state, &user), board, space, to).await?;
    Ok(())
}

/// Moves a space, with everything in it, to the trash, ending any of its
/// presentations being presented live.
#[post("/api/boards/{board}/spaces/{space}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    Ok(actions::spaces::trash(&Actor::app(&state, &user), board, space).await?)
}

/// The spaces in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/spaces-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_spaces(board: Uuid) -> Result<Vec<TrashedSpace>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::spaces::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/spaces/{space}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    Ok(actions::spaces::restore(&Actor::app(&state, &user), board, space).await?)
}

/// Deletes a space in the trash for good, with everything in it.
#[post("/api/boards/{board}/spaces/{space}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Delete)).await?;
    db::spaces::delete(&state.db, board, space).await.found_or("no such space in the trash")
}

/// A public space and what's in it (a wiki's pages; a diagram, slides or
/// study space's diagrams, presentations or decks, and notes), for anyone,
/// signed in or not. 404 for one that isn't public, just as for one that
/// doesn't exist.
#[get("/api/wikis/{space}", state: Extension<AppState>)]
pub async fn public_wiki(space: Uuid) -> Result<PublicWiki, HttpError> {
    db::spaces::public_wiki(&state.db, space).await.found_or("no such wiki")
}
