//! A board's work items, on its todo boards: list, add, change, move and
//! reorder (collaborators and up), trash, put back and delete for good
//! (editors and up); on your own private todo board, all of it. Assignees
//! must be on the board too. Their checklists, sub-items and comments, and
//! the todo boards' cycles and labels, need what changing an item does
//! (but a comment is its author's to change, and theirs or an editor's to
//! delete).

use dioxus::prelude::*;
use uuid::Uuid;

use models::work_item::{
    Checklist, Comment, Cycle, CycleInput, Label, LabelInput, SubItem, SubItemChange, TrashedWorkItem, WorkItem,
    WorkItemChange, WorkItemInput, WorkItemState,
};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use models::board::Permission;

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

/// Adds a sub-item to the end of item `number`'s last checklist (made if
/// it has none), and returns it. Apps from before checklists use it.
#[post("/api/boards/{board}/items/{number}/subitems", user: BoardUser, state: Extension<AppState>)]
pub async fn add_subitem(board: Uuid, number: i32, title: String) -> Result<SubItem, HttpError> {
    Ok(actions::work_items::add_subitem(&Actor::app(&state, &user), board, number, None, title).await?)
}

/// Item `number`'s checklists, in order, each with its sub-items.
#[get("/api/boards/{board}/items/{number}/checklists", user: BoardUser, state: Extension<AppState>)]
pub async fn list_checklists(board: Uuid, number: i32) -> Result<Vec<Checklist>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), None).await?;
    db::subitems::checklists(&state.db, board, number).await.or_internal()
}

/// Adds an empty checklist to the end of item `number`'s, and returns it.
#[post("/api/boards/{board}/items/{number}/checklists", user: BoardUser, state: Extension<AppState>)]
pub async fn add_checklist(board: Uuid, number: i32, title: String) -> Result<Checklist, HttpError> {
    Ok(actions::work_items::add_checklist(&Actor::app(&state, &user), board, number, title).await?)
}

#[post("/api/boards/{board}/items/{number}/checklists/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_checklist(board: Uuid, number: i32, id: Uuid, title: String) -> Result<(), HttpError> {
    Ok(actions::work_items::rename_checklist(&Actor::app(&state, &user), board, number, id, title).await?)
}

/// Deletes a checklist and its sub-items.
#[post("/api/boards/{board}/items/{number}/checklists/{id}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_checklist(board: Uuid, number: i32, id: Uuid) -> Result<(), HttpError> {
    Ok(actions::work_items::delete_checklist(&Actor::app(&state, &user), board, number, id).await?)
}

/// Adds a sub-item to the end of checklist `checklist`, and returns it.
#[post("/api/boards/{board}/items/{number}/checklists/{checklist}/items", user: BoardUser, state: Extension<AppState>)]
pub async fn add_checklist_item(
    board: Uuid,
    number: i32,
    checklist: Uuid,
    title: String,
) -> Result<SubItem, HttpError> {
    Ok(actions::work_items::add_subitem(&Actor::app(&state, &user), board, number, Some(checklist), title).await?)
}

/// Puts a sub-item into checklist `checklist` on the same item, just
/// before `before` there, or last.
#[post("/api/boards/{board}/items/{number}/subitems/{id}/place-in", user: BoardUser, state: Extension<AppState>)]
pub async fn place_checklist_item(
    board: Uuid,
    number: i32,
    id: Uuid,
    checklist: Uuid,
    before: Option<Uuid>,
) -> Result<(), HttpError> {
    Ok(actions::work_items::place_subitem(&Actor::app(&state, &user), board, number, id, Some(checklist), before)
        .await?)
}

/// Renames a sub-item or ticks it.
#[post("/api/boards/{board}/items/{number}/subitems/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn change_subitem(board: Uuid, number: i32, id: Uuid, change: SubItemChange) -> Result<(), HttpError> {
    Ok(actions::work_items::change_subitem(&Actor::app(&state, &user), board, number, id, change).await?)
}

/// Puts a sub-item just before `before` among its item's, or last.
#[post("/api/boards/{board}/items/{number}/subitems/{id}/place", user: BoardUser, state: Extension<AppState>)]
pub async fn place_subitem(board: Uuid, number: i32, id: Uuid, before: Option<Uuid>) -> Result<(), HttpError> {
    Ok(actions::work_items::place_subitem(&Actor::app(&state, &user), board, number, id, None, before).await?)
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

/// Item `number`'s comments, oldest first.
#[get("/api/boards/{board}/items/{number}/comments", user: BoardUser, state: Extension<AppState>)]
pub async fn list_comments(board: Uuid, number: i32) -> Result<Vec<Comment>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::WorkItem(number), None).await?;
    db::item_comments::list(&state.db, board, number).await.or_internal()
}

/// Adds a comment to item `number`, and returns it.
#[post("/api/boards/{board}/items/{number}/comments", user: BoardUser, state: Extension<AppState>)]
pub async fn add_comment(board: Uuid, number: i32, body: String) -> Result<Comment, HttpError> {
    Ok(actions::work_items::add_comment(&Actor::app(&state, &user), board, number, body).await?)
}

/// Changes the text of a comment of yours, and returns it.
#[post("/api/boards/{board}/items/{number}/comments/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn edit_comment(board: Uuid, number: i32, id: Uuid, body: String) -> Result<Comment, HttpError> {
    Ok(actions::work_items::edit_comment(&Actor::app(&state, &user), board, number, id, body).await?)
}

#[post("/api/boards/{board}/items/{number}/comments/{id}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_comment(board: Uuid, number: i32, id: Uuid) -> Result<(), HttpError> {
    Ok(actions::work_items::delete_comment(&Actor::app(&state, &user), board, number, id).await?)
}

/// Todo board `space`'s labels, by name.
#[get("/api/boards/{board}/spaces/{space}/labels", user: BoardUser, state: Extension<AppState>)]
pub async fn list_labels(board: Uuid, space: Uuid) -> Result<Vec<Label>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    db::labels::list(&state.db, board, space).await.or_internal()
}

/// Adds a label to todo board `space`; returns its labels as they are now.
#[post("/api/boards/{board}/spaces/{space}/labels", user: BoardUser, state: Extension<AppState>)]
pub async fn create_label(board: Uuid, space: Uuid, input: LabelInput) -> Result<Vec<Label>, HttpError> {
    Ok(actions::work_items::create_label(&Actor::app(&state, &user), board, space, input).await?)
}

/// Renames a label or changes its color; returns its todo board's labels.
#[post("/api/boards/{board}/labels/{id}", user: BoardUser, state: Extension<AppState>)]
pub async fn update_label(board: Uuid, id: Uuid, input: LabelInput) -> Result<Vec<Label>, HttpError> {
    Ok(actions::work_items::update_label(&Actor::app(&state, &user), board, id, input).await?)
}

/// Deletes a label, taking it off every item; returns its todo board's
/// labels.
#[post("/api/boards/{board}/labels/{id}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_label(board: Uuid, id: Uuid) -> Result<Vec<Label>, HttpError> {
    Ok(actions::work_items::delete_label(&Actor::app(&state, &user), board, id).await?)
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
