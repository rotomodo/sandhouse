//! A board's project spaces: add one, rename it or change its icon, put
//! them in order, make a wiki public, make one private or share it, and
//! trash, restore or delete one. Adding and changing take
//! `Permission::Spaces`; the trash, `Delete`; publishing, `Publish`.
//!
//! A private space is its creator's alone (`Space::private`): any member
//! can add one, and does what they like with it whatever their role;
//! nobody else sees it (`boards::ensure_in`). Only the creator makes a
//! shared space private; sharing one takes `Spaces`, as adding a shared
//! one does. What's in each is in `pages`, `work_items` and
//! `study`; the list comes with the side panel (`boards::board_nav`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::space::{PublicWiki, Space, SpaceKind, TrashedSpace};

#[cfg(feature = "server")]
use crate::boards::{ensure_can, ensure_in, ensure_member};
#[cfg(feature = "server")]
use models::board::Permission;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::CurrentUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Adds a space after the others, and returns it. With no title, it's
/// named after its kind (`SpaceKind::default_title`). Any member can add a
/// `private` one, just for them.
#[post("/api/boards/{board}/spaces", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_space(
    board: Uuid,
    kind: SpaceKind,
    title: String,
    emoji: Option<String>,
    private: bool,
) -> Result<Space, HttpError> {
    Ok(actions::spaces::create(&Actor::app(&state, &user), board, kind, &title, emoji, private).await?)
}

/// A new title, and an emoji or (`None`) the kind's icon.
#[post("/api/boards/{board}/spaces/{space}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_space(board: Uuid, space: Uuid, title: String, emoji: Option<String>) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Spaces)).await?;
    let (title, emoji) = actions::spaces::checked(&title, emoji)?;
    db::spaces::update(&state.db, board, space, &title, emoji.as_deref()).await.found_or("no such space, or it's in the trash")
}

/// Moves a space just before space `before`, or last.
#[post("/api/boards/{board}/spaces/{space}/move", user: CurrentUser, state: Extension<AppState>)]
pub async fn move_space(board: Uuid, space: Uuid, before: Option<Uuid>) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Spaces)).await?;
    db::spaces::place(&state.db, board, space, before).await.found_or("no such space, or it's in the trash")
}

/// Makes a wiki readable by anyone with the link (`/w/<space>`), or members
/// only again. Not a private one: share it with the board first.
#[post("/api/boards/{board}/spaces/{space}/public", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_space_public(board: Uuid, space: Uuid, public: bool) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Publish).await?;
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::spaces::set_public(&state.db, board, space, public).await.found_or("no such wiki, or it's in the trash or private")?;
    tracing::info!(board = %board, space = %space, public, "changed who can read a wiki");
    Ok(())
}

/// Makes a space private to you, who created it (a public wiki stops being
/// public), or shares your private space with the board, which takes
/// `Permission::Spaces`.
#[post("/api/boards/{board}/spaces/{space}/private", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_space_private(board: Uuid, space: Uuid, private: bool) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    if !private {
        ensure_can(&state, board, user.0.id, Permission::Spaces).await?;
    }
    let set = db::spaces::set_private(&state.db, board, space, user.0.id, private).await.or_internal()?;
    let refusal = if private {
        "only whoever added a space can make it private, and it can't be in the trash or private already"
    } else {
        "no such private space of yours, or it's in the trash"
    };
    set.or_bad_request(refusal)?;
    tracing::info!(board = %board, space = %space, private, "changed who can see a space");
    Ok(())
}

/// Moves a space, with everything in it, to the trash, ending any of its
/// presentations being presented live.
#[post("/api/boards/{board}/spaces/{space}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Delete)).await?;
    db::spaces::trash(&state.db, board, space, user.0.id).await.found_or("no such space, or it's in the trash already")?;
    for session in state.presenting.live(board) {
        if let Ok(Some(found)) = db::presentations::find(&state.db, board, session.presentation).await
            && found.space_id == space
        {
            state.presenting.end(session.presentation);
        }
    }
    Ok(())
}

/// The spaces in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/spaces-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_spaces(board: Uuid) -> Result<Vec<TrashedSpace>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::spaces::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/spaces/{space}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Delete)).await?;
    db::spaces::restore(&state.db, board, space).await.found_or("no such space in the trash")
}

/// Deletes a space in the trash for good, with everything in it.
#[post("/api/boards/{board}/spaces/{space}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_space(board: Uuid, space: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Delete)).await?;
    db::spaces::delete(&state.db, board, space).await.found_or("no such space in the trash")
}

/// A public wiki and its pages, for anyone, signed in or not. 404 for one
/// that isn't public, just as for one that doesn't exist.
#[get("/api/wikis/{space}", state: Extension<AppState>)]
pub async fn public_wiki(space: Uuid) -> Result<PublicWiki, HttpError> {
    db::spaces::public_wiki(&state.db, space).await.found_or("no such wiki")
}
