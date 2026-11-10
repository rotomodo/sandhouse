//! A board's space documents kept on a device (`models::sync`,
//! `backend::actions::sync`): what's there and what's new, and edits back,
//! documents made on the device too.

use dioxus::prelude::*;
use uuid::Uuid;

use models::sync::{BoardDocs, Known, PushDoc, Pushed};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    state::AppState,
};

/// Every document on the board you see, with the contents of those `known`
/// is behind on: of those out of the trash, and those in `wanted` (open,
/// maybe in the trash). `more`: ask again for the rest.
#[post("/api/boards/{board}/sync/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_board(board: Uuid, known: Vec<Known>, wanted: Vec<Uuid>) -> Result<BoardDocs, HttpError> {
    Ok(actions::sync::pull(&Actor::app(&state, &user), board, &known, &wanted).await?)
}

/// Edits to the board's documents (new ones with where they go), in one
/// go: what became of each, in order. Safe to send again.
#[post("/api/boards/{board}/sync/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_board(board: Uuid, docs: Vec<PushDoc>) -> Result<Vec<Pushed>, HttpError> {
    Ok(actions::sync::push(&Actor::app(&state, &user), board, &docs).await?)
}
