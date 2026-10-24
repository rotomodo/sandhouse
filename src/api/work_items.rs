//! A board's work items, on its todo boards: list, add, change, move and
//! reorder (collaborators and up), trash, put back and delete for good
//! (editors and up); on your own private todo board, all of it. Assignees
//! must be on the board too.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::work_item::{TrashedWorkItem, WorkItem, WorkItemInput, WorkItemState};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_in, ensure_member},
    models::{board::Permission, inbox::NoticeKind},
    server::{
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// What's on todo board `space` and not in the trash, each state's in its
/// order.
#[get("/api/boards/{board}/spaces/{space}/items", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_work_items(board: Uuid, space: Uuid) -> Result<Vec<WorkItem>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::work_items::list(&state.db, board, space).await.or_internal()
}

/// An item, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/items/{number}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_work_item(board: Uuid, number: i32) -> Result<WorkItem, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), None).await?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    item.or_not_found("no such work item")
}

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's.
#[post("/api/boards/{board}/spaces/{space}/items", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_work_item(board: Uuid, space: Uuid, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    user.require_verified()?;
    let input = checked(&state, board, user.0.id, Holder::Space(space), input).await?;
    let number = db::work_items::create(&state.db, board, space, user.0.id, &input).await.or_internal()?;
    let number = number.or_not_found("no such todo board, or it's in the trash")?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    let item = item.or_not_found("no such work item")?;
    db::inbox::notify_members(&state.db, board, NoticeKind::WorkItem, user.0.id, Some(item.id)).await.or_internal()?;
    Ok(item)
}

/// Saves the whole item as changed, and returns it as saved.
#[post("/api/boards/{board}/items/{number}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_work_item(board: Uuid, number: i32, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    let input = checked(&state, board, user.0.id, Holder::WorkItem(number), input).await?;
    let updated = db::work_items::update(&state.db, board, number, &input).await.or_internal()?;
    updated.or_not_found("no such work item, or it's in the trash")?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    item.or_not_found("no such work item")
}

/// Moves an item to the top of another state's, without touching the rest
/// of it.
#[post("/api/boards/{board}/items/{number}/state", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_work_item_state(board: Uuid, number: i32, to: WorkItemState) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Edit)).await?;
    let moved = db::work_items::set_state(&state.db, board, number, to).await.or_internal()?;
    moved.or_not_found("no such work item, or it's in the trash")
}

/// Drops an item where it was dragged: into state `to`, just before item
/// `before`, or last if that's `None`.
#[post("/api/boards/{board}/items/{number}/move", user: CurrentUser, state: Extension<AppState>)]
pub async fn move_work_item(board: Uuid, number: i32, to: WorkItemState, before: Option<i32>) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Edit)).await?;
    let moved = db::work_items::place(&state.db, board, number, to, before).await.or_internal()?;
    moved.or_not_found("no such work item, or it's in the trash")
}

#[post("/api/boards/{board}/items/{number}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Delete)).await?;
    let trashed = db::work_items::trash(&state.db, board, number, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such work item, or it's in the trash already")
}

/// The items in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/items-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_work_items(board: Uuid) -> Result<Vec<TrashedWorkItem>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::work_items::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/items/{number}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Delete)).await?;
    let restored = db::work_items::restore(&state.db, board, number).await.or_internal()?;
    restored.or_not_found("no such work item in the trash")
}

/// Deletes an item in the trash for good.
#[post("/api/boards/{board}/items/{number}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), Some(Permission::Delete)).await?;
    let deleted = db::work_items::delete(&state.db, board, number).await.or_internal()?;
    deleted.or_not_found("no such work item in the trash")
}

/// Trims and validates an input from a member of `board` who may edit
/// `thing` (a todo board, or an item on one), and checks its assignee is on
/// the board too.
#[cfg(feature = "server")]
async fn checked(state: &AppState, board: Uuid, user: Uuid, thing: Holder, input: WorkItemInput) -> Result<WorkItemInput, HttpError> {
    ensure_in(state, board, user, thing, Some(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(bad_request)?;
    if let Some(assignee) = input.assignee_id {
        let theirs = db::boards::membership(&state.db, board, assignee).await.or_internal()?;
        theirs.is_some_and(|m| m.is_member()).or_bad_request("they aren't on this board")?;
    }
    Ok(input)
}
