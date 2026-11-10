//! Space documents (`models::space_doc`) that aren't edits (those go with
//! the board's sync, `api::sync`): moving, trashing and deleting any
//! document, for kinds with no calls of their own for it, and folders in
//! the trash (`models::folder`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::folder::TrashedFolder;

#[cfg(feature = "server")]
use crate::boards::ensure_member;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db,
    error::OrInternal,
    state::AppState,
};

/// Moves a document (a page, a folder, a deck, ...) within its space:
/// into folder `parent` (or a page under a page; `None` for the top), just
/// before `before` there, or last.
#[post("/api/boards/{board}/space-docs/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_space_doc(
    board: Uuid,
    doc: Uuid,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> Result<(), HttpError> {
    Ok(actions::space_docs::place(&Actor::app(&state, &user), board, doc, parent, before).await?)
}

/// Moves a document, with everything in it, to the trash.
#[post("/api/boards/{board}/space-docs/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_space_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    Ok(actions::space_docs::trash(&Actor::app(&state, &user), board, doc).await?)
}

/// Takes a document out of the trash, with what went in with it.
#[post("/api/boards/{board}/space-docs/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_space_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    Ok(actions::space_docs::restore(&Actor::app(&state, &user), board, doc).await?)
}

/// Deletes a document in the trash for good, with what's in it.
#[post("/api/boards/{board}/space-docs/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_space_doc(board: Uuid, doc: Uuid) -> Result<(), HttpError> {
    Ok(actions::space_docs::delete(&Actor::app(&state, &user), board, doc).await?)
}

/// The folders in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/folders-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_folders(board: Uuid) -> Result<Vec<TrashedFolder>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::space_docs::trashed_folders(&state.db, board, user.0.id).await.or_internal()
}
