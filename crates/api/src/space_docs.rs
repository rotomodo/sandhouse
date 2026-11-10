//! Space documents (`models::space_doc`): an app opens one, catches up on
//! it and sends its edits (raw Loro), which the server checks and keeps in
//! order (`backend::actions::space_docs`). The gateway's `Topic::SpaceDoc`
//! says when to catch up.
//!
//! Reading takes what reading its space does; sending edits,
//! `Permission::Edit`.

use dioxus::prelude::*;
use uuid::Uuid;

use models::{collab::Bytes, space_doc::DocState};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    state::AppState,
};

/// What an app with edits up to `since` is missing; with `None`, the whole
/// document, to start from.
#[post("/api/boards/{board}/space-docs/state", user: BoardUser, state: Extension<AppState>)]
pub async fn space_doc_state(board: Uuid, doc: Uuid, since: Option<i64>) -> Result<DocState, HttpError> {
    Ok(actions::space_docs::state(&Actor::app(&state, &user), board, doc, since).await?)
}

/// An app's edits (any number put together), returning the edit the
/// document is then at. Safe to send again: what it already has changes
/// nothing. A refused one (400) means start over from the server's.
#[post("/api/boards/{board}/space-docs/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_space_doc(board: Uuid, doc: Uuid, edit: Bytes) -> Result<i64, HttpError> {
    Ok(actions::space_docs::push(&Actor::app(&state, &user), board, doc, &edit.0).await?)
}
