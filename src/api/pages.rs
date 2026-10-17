//! A board's pages: Markdown notes that nest. Any member can add, edit,
//! duplicate, move and trash them, and empty the trash; the last save wins. The
//! page tree comes with the board's side panel (`boards::board_nav`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::page::{Page, PageSummary, TrashedPage};

#[cfg(feature = "server")]
use crate::{
    api::boards::ensure_member,
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Every page on the board but those in the trash, oldest first;
/// `parent_id` makes the tree.
#[get("/api/boards/{board}/pages", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_pages(board: Uuid) -> Result<Vec<PageSummary>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::pages::list(&state.db, board).await.or_internal()
}

/// A page, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/pages/{page}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_page(board: Uuid, page: Uuid) -> Result<Page, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    found.or_not_found("no such page")
}

/// Adds an empty page, under `parent` if given, and returns its id.
#[post("/api/boards/{board}/pages", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_page(board: Uuid, parent: Option<Uuid>, title: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_member(&state, board, user.0.id).await?;
    let title = title.trim();
    Page::validate(title, "").map_err(bad_request)?;
    let id = db::pages::create(&state.db, board, parent, user.0.id, title).await.or_internal()?;
    id.or_not_found("no such page to put it under")
}

/// Saves the title and body, and returns the page as saved.
#[post("/api/boards/{board}/pages/{page}", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_page(board: Uuid, page: Uuid, title: String, body: String) -> Result<Page, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let title = title.trim();
    Page::validate(title, &body).map_err(bad_request)?;
    let saved = db::pages::save(&state.db, board, page, user.0.id, title, &body).await.or_internal()?;
    saved.or_not_found("this page has been moved to the trash or deleted")?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    found.or_not_found("no such page")
}

/// Gives the page a new title, leaving its body be.
#[post("/api/boards/{board}/pages/{page}/rename", user: CurrentUser, state: Extension<AppState>)]
pub async fn rename_page(board: Uuid, page: Uuid, title: String) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let title = title.trim();
    Page::validate(title, "").map_err(bad_request)?;
    let renamed = db::pages::rename(&state.db, board, page, user.0.id, title).await.or_internal()?;
    renamed.or_not_found("this page has been moved to the trash or deleted")
}

/// Copies the page, with every page under it, and returns the copy's id.
#[post("/api/boards/{board}/pages/{page}/duplicate", user: CurrentUser, state: Extension<AppState>)]
pub async fn duplicate_page(board: Uuid, page: Uuid) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_member(&state, board, user.0.id).await?;
    let copy = db::pages::duplicate(&state.db, board, page, user.0.id).await.or_internal()?;
    copy.or_not_found("no such page")
}

/// Moves the page, with every page under it, where it was dragged: under
/// `parent` (or to the top), just before page `before`, or last there if
/// that's `None`.
#[post("/api/boards/{board}/pages/{page}/move", user: CurrentUser, state: Extension<AppState>)]
pub async fn move_page(board: Uuid, page: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let moved = db::pages::place(&state.db, board, page, parent, before).await.or_internal()?;
    if !moved {
        return Err(bad_request(
            "it can't go there: it or the page it was going in is gone or in the trash, or that page is inside it".into(),
        ));
    }
    Ok(())
}

/// Moves the page, with every page under it, to the trash.
#[post("/api/boards/{board}/pages/{page}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let trashed = db::pages::trash(&state.db, board, page, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such page")
}

/// What's in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_pages(board: Uuid) -> Result<Vec<TrashedPage>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::pages::trashed(&state.db, board).await.or_internal()
}

/// Takes the page out of the trash, with the pages that went in with it.
#[post("/api/boards/{board}/pages/{page}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let restored = db::pages::restore(&state.db, board, page).await.or_internal()?;
    restored.or_not_found("no such page in the trash")
}

/// Deletes a page in the trash for good, with every page under it.
#[post("/api/boards/{board}/pages/{page}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let deleted = db::pages::delete(&state.db, board, page).await.or_internal()?;
    deleted.or_not_found("no such page in the trash")
}
