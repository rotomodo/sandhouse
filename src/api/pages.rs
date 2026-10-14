//! A board's pages: Markdown notes that nest. Any member can add, edit and
//! delete them; the last save wins. The page tree comes with the board's
//! side panel (`boards::board_nav`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::page::{Page, PageSummary};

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

/// Every page on the board, oldest first; `parent_id` makes the tree.
#[get("/api/boards/{board}/pages", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_pages(board: Uuid) -> Result<Vec<PageSummary>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::pages::list(&state.db, board).await.or_internal()
}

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
    saved.or_not_found("no such page")?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    found.or_not_found("no such page")
}

/// Deletes the page and every page under it.
#[post("/api/boards/{board}/pages/{page}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let deleted = db::pages::delete(&state.db, board, page).await.or_internal()?;
    deleted.or_not_found("no such page")
}
