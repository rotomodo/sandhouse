//! A board's pages, in its spaces: Markdown notes that nest. Any member can
//! read them and their history; collaborators and up add, edit, duplicate
//! and move them, and put back an old revision; editors and up trash them,
//! put them back and delete them for good. The editor sends its typing as
//! edits to the page's shared document (`api::docs`); the whole-body saves
//! here (`save_page_over`, over the version they started from, and
//! `save_page`) are for apps released before that, and the server merges
//! them in as edits.
//! The page trees come with the board's side panel (`boards::board_nav`).
//!
//! Wiki pages are read with what links to them (`wiki_page`), and pages in
//! a public wiki by anyone (`public_wiki_page`). A wiki is searched by its
//! board (`search_wiki`) and, once public, by anyone (`search_public_wiki`).

use chrono::NaiveDateTime;
use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    page::{Page, PageHistory, PageVisibility, RevisionView, Saved, TrashedPage},
    space::Visibility,
    wiki::{WikiHit, WikiPageView},
};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use models::{board::Permission, wiki};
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

/// A page, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/pages/{page}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_page(board: Uuid, page: Uuid) -> Result<Page, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    db::pages::find(&state.db, board, page).await.found_or("no such page")
}

/// Adds an empty page to `space`, under `parent` if given, and returns its
/// id.
#[post("/api/boards/{board}/pages", user: BoardUser, state: Extension<AppState>)]
pub async fn create_page(board: Uuid, space: Uuid, parent: Option<Uuid>, title: String) -> Result<Uuid, HttpError> {
    Ok(actions::pages::create(&Actor::app(&state, &user), board, space, parent, &title, "").await?)
}

/// A page's version, so an editor can tell when someone else saved. For
/// apps released before pages were edited together (`api::docs`).
#[get("/api/boards/{board}/pages/{page}/version", user: BoardUser, state: Extension<AppState>)]
pub async fn page_version(board: Uuid, page: Uuid) -> Result<i32, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Page(page), None).await?;
    db::pages::version(&state.db, board, page).await.found_or("no such page")
}

/// Saves the title and body over version `base`: `Saved::Saved` with the
/// page as saved, or `Saved::Behind` with someone else's newer one, to
/// merge with and try again.
#[post("/api/boards/{board}/pages/{page}/save", user: BoardUser, state: Extension<AppState>)]
pub async fn save_page_over(board: Uuid, page: Uuid, base: i32, title: String, body: String) -> Result<Saved, HttpError> {
    Ok(actions::pages::save(&Actor::app(&state, &user), board, page, Some(base), &title, &body).await?)
}

/// Saves the title and body over whatever's there, and returns the page as
/// saved. Only for the apps released before pages had versions, which
/// still call it; the app itself uses `api::docs`. Remove it once
/// `MIN_APP_VERSION` is past them.
#[post("/api/boards/{board}/pages/{page}", user: BoardUser, state: Extension<AppState>)]
pub async fn save_page(board: Uuid, page: Uuid, title: String, body: String) -> Result<Page, HttpError> {
    match actions::pages::save(&Actor::app(&state, &user), board, page, None, &title, &body).await? {
        Saved::Saved { page } | Saved::Behind { latest: page } => Ok(page),
    }
}

/// Gives the page a new title, leaving its body be.
#[post("/api/boards/{board}/pages/{page}/rename", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_page(board: Uuid, page: Uuid, title: String) -> Result<(), HttpError> {
    Ok(actions::pages::rename(&Actor::app(&state, &user), board, page, &title).await?)
}

/// Gives the page an emoji for its icon, or (`None`) takes it away.
#[post("/api/boards/{board}/pages/{page}/emoji", user: BoardUser, state: Extension<AppState>)]
pub async fn set_page_emoji(board: Uuid, page: Uuid, emoji: Option<String>) -> Result<(), HttpError> {
    Ok(actions::pages::set_emoji(&Actor::app(&state, &user), board, page, emoji.as_deref()).await?)
}

/// Who sees the page: its own limit, and who sees what it's in.
#[get("/api/boards/{board}/pages/{page}/visibility", user: BoardUser, state: Extension<AppState>)]
pub async fn page_visibility(board: Uuid, page: Uuid) -> Result<PageVisibility, HttpError> {
    Ok(actions::pages::visibility(&Actor::app(&state, &user), board, page).await?)
}

/// Limits who sees the page (and the pages under it) to fewer than see
/// what it's in, or (`None`) takes its limit away; answers the limit as
/// saved (a list of people always has whoever chose them).
#[post("/api/boards/{board}/pages/{page}/visibility", user: BoardUser, state: Extension<AppState>)]
pub async fn set_page_visibility(board: Uuid, page: Uuid, to: Option<Visibility>) -> Result<Option<Visibility>, HttpError> {
    Ok(actions::pages::set_visibility(&Actor::app(&state, &user), board, page, to).await?)
}

/// Makes the page a template (new pages can be made from it), or stops
/// it being one.
#[post("/api/boards/{board}/pages/{page}/template", user: BoardUser, state: Extension<AppState>)]
pub async fn set_page_template(board: Uuid, page: Uuid, template: bool) -> Result<(), HttpError> {
    Ok(actions::pages::set_template(&Actor::app(&state, &user), board, page, template).await?)
}

/// A new page from page `template`, with copies of the pages under it, in
/// `space` under `parent` if given; returns its id. `at` is the maker's
/// local time, for its `{{date}}` and `{{time}}` (see
/// `models::page::TemplateFill`).
#[post("/api/boards/{board}/templates/use", user: BoardUser, state: Extension<AppState>)]
pub async fn create_page_from_template(
    board: Uuid,
    template: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    at: Option<NaiveDateTime>,
) -> Result<Uuid, HttpError> {
    Ok(actions::pages::create_from_template(&Actor::app(&state, &user), board, template, space, parent, at).await?)
}

/// Copies the page, with every page under it, and returns the copy's id.
#[post("/api/boards/{board}/pages/{page}/duplicate", user: BoardUser, state: Extension<AppState>)]
pub async fn duplicate_page(board: Uuid, page: Uuid) -> Result<Uuid, HttpError> {
    Ok(actions::pages::duplicate(&Actor::app(&state, &user), board, page).await?)
}

/// Moves the page, with every page under it, where it was dragged in its
/// space: under `parent` (or to the top), just before page `before`, or
/// last there if that's `None`.
#[post("/api/boards/{board}/pages/{page}/move", user: BoardUser, state: Extension<AppState>)]
pub async fn move_page(board: Uuid, page: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> Result<(), HttpError> {
    Ok(actions::pages::place(&Actor::app(&state, &user), board, page, parent, before).await?)
}

/// Moves the page, with every page under it, to the trash.
#[post("/api/boards/{board}/pages/{page}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_page(board: Uuid, page: Uuid) -> Result<(), HttpError> {
    Ok(actions::pages::trash(&Actor::app(&state, &user), board, page).await?)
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
    ensure_in(&state, board, user.0.id, Holder::Page(page), Some(Permission::Delete)).await?;
    db::pages::delete(&state.db, board, page).await.found_or("no such page in the trash")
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
    let pages = db::pages::in_space(&state.db, found.space_id, Some(user.0.id)).await.or_internal()?;
    let mut linked_from = db::pages::linked_from(&state.db, board, page, Some(user.0.id)).await.or_internal()?;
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
    db::pages::search_wiki(&state.db, space, Some((board, user.0.id)), &text, WIKI_HITS).await.or_internal()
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
    // Its pages are those out of the trash without a limit (`PageLimit`).
    let listed = wiki.pages.iter().any(|listed| listed.id == page);
    let found = found.filter(|found| found.space_id == space && found.trashed_at.is_none() && listed);
    let mut found = found.or_not_found("no such page")?;
    // Readers outside the board don't need to know who wrote it.
    found.created_by = None;
    found.updated_by = None;
    let mut linked_from = db::pages::linked_from(&state.db, wiki.space.board_id, page, None).await.or_internal()?;
    wiki::sort_by_reading(&wiki.pages, &mut linked_from);
    Ok(WikiPageView { page: found, pages: wiki.pages, linked_from })
}
