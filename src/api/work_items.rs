//! A board's work items: list, add, change, move between states, delete.
//! Any member can do any of it; assignees must be on the board too.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::work_item::{WorkItem, WorkItemInput, WorkItemState};

#[cfg(feature = "server")]
use crate::{
    api::boards::ensure_member,
    models::inbox::NoticeKind,
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Newest first.
#[get("/api/boards/{board}/items", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_work_items(board: Uuid) -> Result<Vec<WorkItem>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::work_items::list(&state.db, board).await.or_internal()
}

#[get("/api/boards/{board}/items/{number}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_work_item(board: Uuid, number: i32) -> Result<WorkItem, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    item.or_not_found("no such work item")
}

/// Adds an item with the board's next number.
#[post("/api/boards/{board}/items", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_work_item(board: Uuid, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    user.require_verified()?;
    let input = checked(&state, board, user.0.id, input).await?;
    let number = db::work_items::create(&state.db, board, user.0.id, &input).await.or_internal()?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    let item = item.or_not_found("no such work item")?;
    db::inbox::notify_members(&state.db, board, NoticeKind::WorkItem, user.0.id, Some(item.id)).await.or_internal()?;
    Ok(item)
}

/// Saves the whole item as changed, and returns it as saved.
#[post("/api/boards/{board}/items/{number}", user: CurrentUser, state: Extension<AppState>)]
pub async fn update_work_item(board: Uuid, number: i32, input: WorkItemInput) -> Result<WorkItem, HttpError> {
    let input = checked(&state, board, user.0.id, input).await?;
    let updated = db::work_items::update(&state.db, board, number, &input).await.or_internal()?;
    updated.or_not_found("no such work item")?;
    let item = db::work_items::find(&state.db, board, number).await.or_internal()?;
    item.or_not_found("no such work item")
}

/// Moves an item to another state, without touching the rest of it.
#[post("/api/boards/{board}/items/{number}/state", user: CurrentUser, state: Extension<AppState>)]
pub async fn set_work_item_state(board: Uuid, number: i32, to: WorkItemState) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let moved = db::work_items::set_state(&state.db, board, number, to).await.or_internal()?;
    moved.or_not_found("no such work item")
}

#[post("/api/boards/{board}/items/{number}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_work_item(board: Uuid, number: i32) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let deleted = db::work_items::delete(&state.db, board, number).await.or_internal()?;
    deleted.or_not_found("no such work item")
}

/// Trims and validates an input from a member of `board`, and checks its
/// assignee is on the board too.
#[cfg(feature = "server")]
async fn checked(state: &AppState, board: Uuid, user: Uuid, input: WorkItemInput) -> Result<WorkItemInput, HttpError> {
    ensure_member(state, board, user).await?;
    let input = input.trimmed();
    input.validate().map_err(bad_request)?;
    if let Some(assignee) = input.assignee_id {
        let theirs = db::boards::membership(&state.db, board, assignee).await.or_internal()?;
        theirs.is_some_and(|m| m.is_member()).or_bad_request("they aren't on this board")?;
    }
    Ok(input)
}
