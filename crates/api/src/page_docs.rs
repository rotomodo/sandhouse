//! Editing a page together (`models::collab`): the page's document for an
//! editor opening it, what's new since it last asked, and its edits, which
//! the server keeps in order and writes back to the page
//! (`backend::db::page_docs`). The gateway's `Topic::Page` says when to
//! pull.

use dioxus::prelude::*;
use uuid::Uuid;

use models::collab::{Bytes, DocState, Pulled, Pushed};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use models::board::Permission;
#[cfg(feature = "server")]
use backend::{
    auth::session::BoardUser,
    db::{self, page_docs::Push, spaces::Holder},
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// The page's whole document, to start editing from.
#[post("/api/boards/{board}/pages/{page}/doc", user: BoardUser, state: Extension<AppState>)]
pub async fn open_page_doc(board: Uuid, page: Uuid) -> Result<DocState, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    db::page_docs::state(&state.db, board, page).await.found_or("no such page")
}

/// What's come in after edit `since` (the `head` it last had).
#[post("/api/boards/{board}/pages/{page}/doc/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_page_doc(board: Uuid, page: Uuid, since: i64) -> Result<Pulled, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    db::page_docs::pull(&state.db, board, page, since).await.found_or("no such page")
}

/// An edit to the page (several put together is one). Safe to send again:
/// one the page already has changes nothing.
#[post("/api/boards/{board}/pages/{page}/doc/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_page_doc(board: Uuid, page: Uuid, edit: Bytes) -> Result<Pushed, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
    match db::page_docs::push(&state.db, board, page, user.0.id, &edit.0).await.or_internal()? {
        Push::Kept(pushed) => Ok(pushed),
        Push::Gone => None.or_not_found("no such page, or it's in the trash"),
        Push::Refused(why) => Err(bad_request(why)),
    }
}
