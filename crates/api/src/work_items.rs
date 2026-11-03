//! A board's work items, on its todo boards: list, add, change, move and
//! reorder (collaborators and up), trash, put back and delete for good
//! (editors and up); on your own private todo board, all of it. Assignees
//! must be on the board too. Their sub-items, and the todo boards' cycles,
//! need what changing an item does.

use dioxus::prelude::*;
use uuid::Uuid;

use models::work_item::{
    Cycle, CycleInput, SubItem, SubItemChange, TrashedWorkItem, WorkItem, WorkItemChange, WorkItemInput, WorkItemState,
};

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

/// Item `number`'s sub-items, in order, in the trash or not.
#[get("/api/boards/{board}/items/{number}/subitems", user: BoardUser, state: Extension<AppState>)]
pub async fn list_subitems(board: Uuid, number: i32) -> Result<Vec<SubItem>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), None).await?;
    db::subitems::list(&state.db, board, number).await.or_internal()
}

/// Adds a sub-item to the end of item `number`'s, and returns it.
#[post("/api/boards/{board}/items/{number}/subitems", user: BoardUser, state: Extension<AppState>)]
pub async fn add_subitem(board: Uuid, number: i32, title: String) -> Result<SubItem, HttpError> {
    Ok(actions::work_items::add_subitem(&Actor::app(&state, &user), board, number, title).await?)
}

/// Renames a sub-item or ticks it.
#[post("/api/boards/{board}/items/{number}/subitems/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn change_subitem(board: Uuid, number: i32, id: Uuid, change: SubItemChange) -> Result<(), HttpError> {
    Ok(actions::work_items::change_subitem(&Actor::app(&state, &user), board, number, id, change).await?)
}

/// Puts a sub-item just before `before` among its item's, or last.
#[post("/api/boards/{board}/items/{number}/subitems/{id}/place", user: BoardUser, state: Extension<AppState>)]
pub async fn place_subitem(board: Uuid, number: i32, id: Uuid, before: Option<Uuid>) -> Result<(), HttpError> {
    Ok(actions::work_items::place_subitem(&Actor::app(&state, &user), board, number, id, before).await?)
}

/// Moves a sub-item to the end of work item `to`'s, on the same board.
#[post("/api/boards/{board}/items/{number}/subitems/{id}/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_subitem(board: Uuid, number: i32, id: Uuid, to: i32) -> Result<(), HttpError> {
    Ok(actions::work_items::move_subitem(&Actor::app(&state, &user), board, number, id, to).await?)
}

/// Makes a sub-item a work item of its own, and returns the new item.
#[post("/api/boards/{board}/items/{number}/subitems/{id}/promote", user: BoardUser, state: Extension<AppState>)]
pub async fn promote_subitem(board: Uuid, number: i32, id: Uuid) -> Result<WorkItem, HttpError> {
    Ok(actions::work_items::promote_subitem(&Actor::app(&state, &user), board, number, id).await?)
}

#[post("/api/boards/{board}/items/{number}/subitems/{id}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_subitem(board: Uuid, number: i32, id: Uuid) -> Result<(), HttpError> {
    Ok(actions::work_items::delete_subitem(&Actor::app(&state, &user), board, number, id).await?)
}

/// Todo board `space`'s cycles, earliest first, with their items counted.
#[get("/api/boards/{board}/spaces/{space}/cycles", user: BoardUser, state: Extension<AppState>)]
pub async fn list_cycles(board: Uuid, space: Uuid) -> Result<Vec<Cycle>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::cycles::list(&state.db, board, space).await.or_internal()
}

/// Adds a cycle to todo board `space`; returns its cycles as they are now.
#[post("/api/boards/{board}/spaces/{space}/cycles", user: BoardUser, state: Extension<AppState>)]
pub async fn create_cycle(board: Uuid, space: Uuid, input: CycleInput) -> Result<Vec<Cycle>, HttpError> {
    Ok(actions::work_items::create_cycle(&Actor::app(&state, &user), board, space, input).await?)
}

/// Renames a cycle or changes its dates; returns its todo board's cycles.
#[post("/api/boards/{board}/cycles/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_cycle(board: Uuid, id: Uuid, input: CycleInput) -> Result<Vec<Cycle>, HttpError> {
    Ok(actions::work_items::update_cycle(&Actor::app(&state, &user), board, id, input).await?)
}

/// Deletes a cycle, its items staying out of any; returns its todo board's
/// cycles.
#[post("/api/boards/{board}/cycles/{id}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_cycle(board: Uuid, id: Uuid) -> Result<Vec<Cycle>, HttpError> {
    Ok(actions::work_items::delete_cycle(&Actor::app(&state, &user), board, id).await?)
}
