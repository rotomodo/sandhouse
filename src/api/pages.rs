//! A board's pages, in its spaces: Markdown notes that nest. Any member can
//! read them and their history; collaborators and up add, edit, duplicate
//! and move them, and put back an old revision; editors and up trash them,
//! put them back and delete them for good. The last save wins. The page
//! trees come with the board's side panel (`boards::board_nav`).
//!
//! Wiki pages are read with what links to them (`wiki_page`), and pages in
//! a public wiki by anyone (`public_wiki_page`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::{
    page::{Page, PageHistory, RevisionView, TrashedPage},
    wiki::WikiPageView,
};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_in, ensure_member},
    models::{board::Permission, wiki},
    server::{
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// A page, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/pages/{page}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_page(board: Uuid, page: Uuid) -> Result<Page, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    found.or_not_found("no such page")
}

/// Adds an empty page to `space`, under `parent` if given, and returns its
/// id.
#[post("/api/boards/{board}/pages", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_page(board: Uuid, space: Uuid, parent: Option<Uuid>, title: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Edit)).await?;
    let title = title.trim();
    Page::validate(title, "").map_err(bad_request)?;
    let id = db::pages::create(&state.db, board, space, parent, user.0.id, title).await.or_internal()?;
    id.or_not_found("no such space, or page to put it under")
}

/// Saves the title and body, and returns the page as saved.
#[post("/api/boards/{board}/pages/{page}", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_page(board: Uuid, page: Uuid, title: String, body: String) -> Result<Page, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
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
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
    let title = title.trim();
    Page::validate(title, "").map_err(bad_request)?;
    let renamed = db::pages::rename(&state.db, board, page, user.0.id, title).await.or_internal()?;
    renamed.or_not_found("this page has been moved to the trash or deleted")
}

/// Copies the page, with every page under it, and returns the copy's id.
#[post("/api/boards/{board}/pages/{page}/duplicate", user: CurrentUser, state: Extension<AppState>)]
pub async fn duplicate_page(board: Uuid, page: Uuid) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
    let copy = db::pages::duplicate(&state.db, board, page, user.0.id).await.or_internal()?;
    copy.or_not_found("no such page")
}

/// Moves the page, with every page under it, where it was dragged in its
/// space: under `parent` (or to the top), just before page `before`, or
/// last there if that's `None`.
#[post("/api/boards/{board}/pages/{page}/move", user: CurrentUser, state: Extension<AppState>)]
pub async fn move_page(board: Uuid, page: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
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
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Delete)).await?;
    let trashed = db::pages::trash(&state.db, board, page, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such page")
}

/// The pages in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_pages(board: Uuid) -> Result<Vec<TrashedPage>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::pages::trashed(&state.db, board, user.0.id).await.or_internal()
}

/// Takes the page out of the trash, with the pages that went in with it.
#[post("/api/boards/{board}/pages/{page}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Delete)).await?;
    let restored = db::pages::restore(&state.db, board, page).await.or_internal()?;
    restored.or_not_found("no such page in the trash")
}

/// Deletes a page in the trash for good, with every page under it.
#[post("/api/boards/{board}/pages/{page}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Delete)).await?;
    let deleted = db::pages::delete(&state.db, board, page).await.or_internal()?;
    deleted.or_not_found("no such page in the trash")
}

/// The page and its revisions, newest (the page as it is now) first.
#[get("/api/boards/{board}/pages/{page}/history", user: CurrentUser, state: Extension<AppState>)]
pub async fn page_history(board: Uuid, page: Uuid) -> Result<PageHistory, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    let found = found.or_not_found("no such page")?;
    let revisions = db::pages::history(&state.db, board, page).await.or_internal()?.unwrap_or_default();
    Ok(PageHistory { page: found, revisions })
}

/// One revision in full, with what it changed.
#[get("/api/boards/{board}/pages/{page}/history/{revision}", user: CurrentUser, state: Extension<AppState>)]
pub async fn page_revision(board: Uuid, page: Uuid, revision: Uuid) -> Result<RevisionView, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::revision(&state.db, board, page, revision).await.or_internal()?;
    found.or_not_found("no such revision")
}

/// Puts the page back to what a revision said, as a new revision.
#[post("/api/boards/{board}/pages/{page}/history/{revision}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_revision(board: Uuid, page: Uuid, revision: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Edit)).await?;
    let restored = db::pages::restore_revision(&state.db, board, page, revision, user.0.id).await.or_internal()?;
    restored.or_not_found("no such revision, or the page is in the trash")
}

/// A page read as a wiki page: with its space's pages, for the contents
/// and links, and the pages linking to it.
#[get("/api/boards/{board}/wiki/{page}", user: CurrentUser, state: Extension<AppState>)]
pub async fn wiki_page(board: Uuid, page: Uuid) -> Result<WikiPageView, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::find(&state.db, board, page).await.or_internal()?;
    let found = found.or_not_found("no such page")?;
    let pages = db::pages::in_space(&state.db, found.space_id).await.or_internal()?;
    let mut linked_from = db::pages::linked_from(&state.db, board, page).await.or_internal()?;
    wiki::sort_by_reading(&pages, &mut linked_from);
    Ok(WikiPageView { page: found, pages, linked_from })
}

/// A page of a public wiki, for anyone, signed in or not. 404 unless the
/// wiki is public and the page is in it, out of the trash.
#[get("/api/wikis/{space}/pages/{page}", state: Extension<AppState>)]
pub async fn public_wiki_page(space: Uuid, page: Uuid) -> Result<WikiPageView, HttpError> {
    let wiki = db::spaces::public_wiki(&state.db, space).await.or_internal()?;
    let wiki = wiki.or_not_found("no such page")?;
    let found = db::pages::find(&state.db, wiki.space.board_id, page).await.or_internal()?;
    let found = found.filter(|found| found.space_id == space && found.trashed_at.is_none());
    let mut found = found.or_not_found("no such page")?;
    // Readers outside the board don't need to know who wrote it.
    found.created_by = None;
    found.updated_by = None;
    let mut linked_from = db::pages::linked_from(&state.db, wiki.space.board_id, page).await.or_internal()?;
    wiki::sort_by_reading(&wiki.pages, &mut linked_from);
    Ok(WikiPageView { page: found, pages: wiki.pages, linked_from })
}
