//! A board's space documents kept on a device (`models::sync`,
//! `backend::actions::sync`): what's there and what's new, and edits back,
//! documents made on the device too.

use dioxus::prelude::*;
use uuid::Uuid;

use models::sync::{BoardDocs, BoardMark, Known, OpenedDocs, PushDoc, Pushed};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::{BoardUser, CurrentUser},
    state::AppState,
};

/// Every document on the board you see, with the contents of those `known`
/// is behind on: of those in `wanted` (open, maybe in the trash), those
/// `known` has, and with `all` every one out of the trash (the apps' copy
/// for offline; apps from before it was asked get it). `more`: ask again
/// for the rest.
#[post("/api/boards/{board}/sync/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_board(
    board: Uuid,
    known: Vec<Known>,
    wanted: Vec<Uuid>,
    all: Option<bool>,
) -> Result<BoardDocs, HttpError> {
    let all = all.unwrap_or(true);
    Ok(actions::sync::pull(&Actor::app(&state, &user), board, &known, &wanted, all).await?)
}

/// Where each of `boards` you're on stands (`BoardMark`): for the apps,
/// every few minutes, to pull only the boards that changed since.
#[post("/api/sync/marks", user: CurrentUser, state: Extension<AppState>)]
pub async fn board_marks(boards: Vec<Uuid>) -> Result<Vec<(Uuid, BoardMark)>, HttpError> {
    Ok(actions::sync::marks(&Actor::app(&state, &user), &boards).await?)
}

/// Documents `ids`, opened on a device that has none of them yet: those
/// you see, with their contents, and nothing else of the board.
#[post("/api/boards/{board}/sync/open", user: BoardUser, state: Extension<AppState>)]
pub async fn open_docs(board: Uuid, ids: Vec<Uuid>) -> Result<OpenedDocs, HttpError> {
    Ok(actions::sync::open(&Actor::app(&state, &user), board, &ids).await?)
}

/// Edits to the board's documents (new ones with where they go), in one
/// go: what became of each, in order. Safe to send again.
#[post("/api/boards/{board}/sync/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_board(board: Uuid, docs: Vec<PushDoc>) -> Result<Vec<Pushed>, HttpError> {
    Ok(actions::sync::push(&Actor::app(&state, &user), board, &docs).await?)
}
