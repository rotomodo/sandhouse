//! A board's work items, on its todo boards: list, add, change, move and
//! reorder (collaborators and up), trash, put back and delete for good
//! (editors and up); on your own private todo board, all of it. Assignees
//! must be on the board too.

use dioxus::prelude::*;
use uuid::Uuid;

use models::work_item::{TrashedWorkItem, WorkItem, WorkItemChange, WorkItemInput, WorkItemState};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use models::board::Permission;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// What's on todo board `space` and not in the trash, each state's in its
/// order.
#[get("/api/boards/{board}/spaces/{space}/items", user: BoardUser, state: Extension<AppState>)]
pub async fn list_work_items(board: Uuid, space: Uuid) -> Result<Vec<WorkItem>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::work_items::list(&state.db, board, space).await.or_internal()
}

/// An item, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/items/{number}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_work_item(board: Uuid, number: i32) -> Result<WorkItem, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), None).await?;
    db::work_items::find(&state.db, board, number).await.found_or("no such work item")
}

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's.
#[post("/api/boards/{board}/spaces/{space}/items", user: BoardUser, state: Extension<AppState>)]
pub async fn create_work_item(board: Uuid, space: Uuid, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    Ok(actions::work_items::create(&Actor::app(&state, &user), board, space, input).await?)
}

/// Changes one field of an item, leaving the rest (and others' changes to
/// them) as they are, and returns it as it is now. Its description is
/// edited together instead (`api::docs`, `DocOf::WorkItem`).
#[post("/api/boards/{board}/items/{number}/change", user: BoardUser, state: Extension<AppState>)]
pub async fn change_work_item(board: Uuid, number: i32, change: WorkItemChange) -> Result<WorkItem, HttpError> {
    Ok(actions::work_items::change(&Actor::app(&state, &user), board, number, change).await?)
}

/// Saves the whole item as changed, and returns it as saved: for apps
/// released before `change_work_item` and the description edited
/// together. Its description, if changed, merges into the shared one.
#[post("/api/boards/{board}/items/{number}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_work_item(board: Uuid, number: i32, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    Ok(actions::work_items::update(&Actor::app(&state, &user), board, number, input).await?)
}

/// Moves an item to the top of another state's, without touching the rest
/// of it.
#[post("/api/boards/{board}/items/{number}/state", user: BoardUser, state: Extension<AppState>)]
pub async fn set_work_item_state(board: Uuid, number: i32, to: WorkItemState) -> Result<(), HttpError> {
    Ok(actions::work_items::set_state(&Actor::app(&state, &user), board, number, to).await?)
}

/// Drops an item where it was dragged: into state `to`, just before item
/// `before`, or last if that's `None`.
#[post("/api/boards/{board}/items/{number}/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_work_item(board: Uuid, number: i32, to: WorkItemState, before: Option<i32>) -> Result<(), HttpError> {
    Ok(actions::work_items::place(&Actor::app(&state, &user), board, number, to, before).await?)
}

#[post("/api/boards/{board}/items/{number}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    Ok(actions::work_items::trash(&Actor::app(&state, &user), board, number).await?)
}

/// The items in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/items-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_work_items(board: Uuid) -> Result<Vec<TrashedWorkItem>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::work_items::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/items/{number}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    Ok(actions::work_items::restore(&Actor::app(&state, &user), board, number).await?)
}

/// Deletes an item in the trash for good.
#[post("/api/boards/{board}/items/{number}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Delete)).await?;
    db::work_items::delete(&state.db, board, number).await.found_or("no such work item in the trash")
}
