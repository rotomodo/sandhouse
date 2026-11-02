//! Editing a page together, as apps released before `api::docs` do it:
//! the same as `open_doc`, `pull_doc` and `push_doc` with `DocOf::Page`.
//! Remove these once `MIN_APP_VERSION` passes those apps (see
//! `docs/guides/native-apps.md`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::collab::{Bytes, DocState, Pulled, Pushed};

#[cfg(feature = "server")]
use crate::docs;
#[cfg(feature = "server")]
use backend::{auth::session::BoardUser, state::AppState};
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use models::collab::DocOf;

/// The page's whole document, to start editing from.
#[post("/api/boards/{board}/pages/{page}/doc", user: BoardUser, state: Extension<AppState>)]
pub async fn open_page_doc(board: Uuid, page: Uuid) -> Result<DocState, HttpError> {
    docs::open(&state, user.0.id, board, DocOf::Page(page)).await
}

/// What's come in after edit `since`.
#[post("/api/boards/{board}/pages/{page}/doc/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_page_doc(board: Uuid, page: Uuid, since: i64) -> Result<Pulled, HttpError> {
    docs::pull(&state, user.0.id, board, DocOf::Page(page), since).await
}

/// An edit to the page. Safe to send again.
#[post("/api/boards/{board}/pages/{page}/doc/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_page_doc(board: Uuid, page: Uuid, edit: Bytes) -> Result<Pushed, HttpError> {
    docs::push(&state, user.0.id, board, DocOf::Page(page), edit).await
}
