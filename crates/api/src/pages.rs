//! A board's pages, in its spaces: Markdown notes that nest. Whoever sees
//! a space can read its pages and their history; collaborators and up
//! add, edit, duplicate and move them, and put back an old revision;
//! editors and up trash them, put them back and delete them for good. A
//! page's title, icon and text are its document's (`PAGE`), made and
//! changed on the device and pushed with the board's other changes
//! (`api::sync`), as are new pages and the page trees.
//!
//! Wiki pages are read with what links to them (`wiki_page`), and pages in
//! a public wiki by anyone (`public_wiki_page`). A wiki is searched by its
//! board (`search_wiki`) and, once public, by anyone (`search_public_wiki`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    page::{PageHistory, RevisionView, TrashedPage},
    wiki::{WikiHit, WikiPageView},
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
use models::wiki;

/// Copies the page, with every page under it, and returns the copy's id.
#[post("/api/boards/{board}/pages/{page}/duplicate", user: BoardUser, state: Extension<AppState>)]
pub async fn duplicate_page(board: Uuid, page: Uuid) -> Result<Uuid, HttpError> {
    Ok(actions::pages::duplicate(&Actor::app(&state, &user), board, page).await?)
}

/// The pages in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_pages(board: Uuid) -> Result<Vec<TrashedPage>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::pages::trashed(&state.db, board, user.0.id).await.or_internal()
}

/// Takes the page out of the trash, with the pages that went in with it.
#[post("/api/boards/{board}/pages/{page}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    Ok(actions::pages::restore(&Actor::app(&state, &user), board, page).await?)
}

/// Deletes a page in the trash for good, with every page under it.
#[post("/api/boards/{board}/pages/{page}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    Ok(actions::pages::delete(&Actor::app(&state, &user), board, page).await?)
}

/// The page and its revisions, newest (the page as it is now) first.
#[get("/api/boards/{board}/pages/{page}/history", user: BoardUser, state: Extension<AppState>)]
pub async fn page_history(board: Uuid, page: Uuid) -> Result<PageHistory, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::find(&state.db, board, page).await.found_or("no such page")?;
    let revisions = db::pages::history(&state.db, board, page).await.or_internal()?.unwrap_or_default();
    Ok(PageHistory { page: found, revisions })
}

/// One revision in full, with what it changed.
#[get("/api/boards/{board}/pages/{page}/history/{revision}", user: BoardUser, state: Extension<AppState>)]
pub async fn page_revision(board: Uuid, page: Uuid, revision: Uuid) -> Result<RevisionView, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    db::pages::revision(&state.db, board, page, revision).await.found_or("no such revision")
}

/// Puts the page back to what a revision said, as a new revision.
#[post("/api/boards/{board}/pages/{page}/history/{revision}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_revision(board: Uuid, page: Uuid, revision: Uuid) -> Result<(), HttpError> {
    Ok(actions::pages::restore_revision(&Actor::app(&state, &user), board, page, revision).await?)
}

/// A page read as a wiki page: with its space's pages, for the contents
/// and links, and the pages linking to it.
#[get("/api/boards/{board}/wiki/{page}", user: BoardUser, state: Extension<AppState>)]
pub async fn wiki_page(board: Uuid, page: Uuid) -> Result<WikiPageView, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    let found = db::pages::find(&state.db, board, page).await.found_or("no such page")?;
    let pages = db::pages::in_space(&state.db, found.space_id).await.or_internal()?;
    let mut linked_from = db::pages::linked_from(&state.db, board, page).await.or_internal()?;
    wiki::sort_by_reading(&pages, &mut linked_from);
    Ok(WikiPageView { page: found, pages, linked_from })
}

/// The most pages a wiki search returns.
#[cfg(feature = "server")]
const WIKI_HITS: i64 = 10;

/// Pages in the wiki `space` that say `query` (`wiki::search_text`), as
/// the viewer may see them. Nothing for too short a query.
#[post("/api/boards/{board}/wikis/{space}/search", user: BoardUser, state: Extension<AppState>)]
pub async fn search_wiki(board: Uuid, space: Uuid, query: String) -> Result<Vec<WikiHit>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let Some(text) = wiki::search_text(&query) else {
        return Ok(Vec::new());
    };
    db::pages::search_wiki(&state.db, space, Some(board), &text, WIKI_HITS).await.or_internal()
}

/// `search_wiki` in a public wiki, for anyone: nothing unless it's public.
#[post("/api/wikis/{space}/search", state: Extension<AppState>)]
pub async fn search_public_wiki(space: Uuid, query: String) -> Result<Vec<WikiHit>, HttpError> {
    let Some(text) = wiki::search_text(&query) else {
        return Ok(Vec::new());
    };
    db::pages::search_wiki(&state.db, space, None, &text, WIKI_HITS).await.or_internal()
}

/// A page of a public wiki, for anyone, signed in or not. 404 unless the
/// wiki is public and the page is in it, out of the trash.
#[get("/api/wikis/{space}/pages/{page}", state: Extension<AppState>)]
pub async fn public_wiki_page(space: Uuid, page: Uuid) -> Result<WikiPageView, HttpError> {
    let wiki = db::spaces::public_wiki(&state.db, space).await.found_or("no such page")?;
    let found = db::pages::find(&state.db, wiki.space.board_id, page).await.or_internal()?;
    // Its pages are those out of the trash.
    let listed = wiki.pages.iter().any(|listed| listed.id == page);
    let found = found.filter(|found| found.space_id == space && found.trashed_at.is_none() && listed);
    let mut found = found.or_not_found("no such page")?;
    // Readers outside the board don't need to know who wrote it.
    found.created_by = None;
    found.updated_by = None;
    let mut linked_from = db::pages::linked_from(&state.db, wiki.space.board_id, page).await.or_internal()?;
    wiki::sort_by_reading(&wiki.pages, &mut linked_from);
    Ok(WikiPageView { page: found, pages: wiki.pages, linked_from })
}
