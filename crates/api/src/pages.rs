//! A board's pages, in its spaces: Markdown notes that nest. A page's
//! title, icon and text are its document's (`PAGE`), made, changed, moved
//! and trashed on the device and pushed with the board's other changes
//! (`api::sync`); copies and history are any document's
//! (`api::space_docs`).
//!
//! Wiki pages are read with what links to them (`wiki_page`), and a public
//! wiki with its open page by anyone (`public_wiki_view`). A wiki is
//! searched by its board (`search_wiki`) and, once public, by anyone
//! (`search_public_wiki`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::wiki::{PublicWikiView, WikiHit, WikiPageView};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::BoardUser,
    db::{self, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use models::wiki;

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

/// A public wiki (or diagram, slides or study space) and its open page,
/// for anyone, signed in or not: `page`, or a wiki's home page without
/// one. One request, so the reader (rendered on the server) waits on one
/// round trip. 404 unless the space is public and the page is in it, out
/// of the trash.
#[get("/api/wikis/{space}/view?page", state: Extension<AppState>)]
pub async fn public_wiki_view(space: Uuid, page: Option<Uuid>) -> Result<PublicWikiView, HttpError> {
    db::pages::public_wiki_view(&state.db, space, page).await.found_or("no such page")
}

/// A page of a public wiki, for anyone: `public_wiki_view` as apps from
/// before it ask. Remove once `MIN_APP_VERSION` is past them (with
/// `spaces::public_wiki`).
#[get("/api/wikis/{space}/pages/{page}", state: Extension<AppState>)]
pub async fn public_wiki_page(space: Uuid, page: Uuid) -> Result<WikiPageView, HttpError> {
    let view = db::pages::public_wiki_view(&state.db, space, Some(page)).await.found_or("no such page")?;
    view.view().or_not_found("no such page")
}
