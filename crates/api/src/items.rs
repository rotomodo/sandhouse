//! Links between things on boards (`models::item`): looking up a text's
//! links for whoever's reading it, and finding things to link to.
//!
//! Each takes the *source*, the item whose text has the links, and checks
//! the reader may see it, as opening it would; what its links show then
//! follows from the source (`backend::db::items`). A public wiki's pages
//! have their own, for anyone.

use dioxus::prelude::*;
use uuid::Uuid;

use models::item::{ItemRef, Linked, LinkTarget};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use models::item::{Audience, ItemKind, MAX_FOUND};
#[cfg(feature = "server")]
use backend::{
    auth::session::BoardUser,
    db::{self, items::Found as FoundItem, spaces::Holder},
    error::OrInternal,
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// The longest search for something to link to.
#[cfg(feature = "server")]
const MAX_QUERY: usize = 100;

/// `source`, on `board`, if `user` may see it there; 404 as if it weren't
/// there otherwise.
#[cfg(feature = "server")]
async fn source_on(state: &AppState, board: Uuid, user: Uuid, source: ItemRef) -> Result<FoundItem, HttpError> {
    let found = db::items::find(&state.db, source).await.or_internal()?;
    let found = found.filter(|found| found.target.board_id == board).or_not_found("no such page")?;
    let holder = match source.kind {
        ItemKind::Page => Holder::Page(source.id),
        ItemKind::WorkItem => Holder::WorkItem(found.target.number.or_not_found("no such work item")?),
        ItemKind::Diagram => Holder::Diagram(source.id),
        ItemKind::Slides => Holder::Presentation(source.id),
        ItemKind::Deck => Holder::Deck(source.id),
    };
    ensure_in(state, board, user, holder, None).await?;
    Ok(found)
}

/// What each of `refs`, the links in `source`'s text, shows to whoever's
/// reading it: its target, or nothing if it's gone or no longer visible.
#[post("/api/boards/{board}/links", user: BoardUser, state: Extension<AppState>)]
pub async fn resolve_links(board: Uuid, source: ItemRef, refs: Vec<ItemRef>) -> Result<Vec<Linked>, HttpError> {
    let source = source_on(&state, board, user.0.id, source).await?;
    db::items::resolve(&state.db, &source, &refs).await.or_internal()
}

/// Things `source` could link to, for the `/link` picker: on its board,
/// out of the trash, at least as visible as it is, with `query` in the
/// title (or the latest, for none).
#[post("/api/boards/{board}/links/find", user: BoardUser, state: Extension<AppState>)]
pub async fn find_link_targets(board: Uuid, source: ItemRef, query: String) -> Result<Vec<LinkTarget>, HttpError> {
    let source = source_on(&state, board, user.0.id, source).await?;
    let query: String = query.trim().chars().take(MAX_QUERY).collect();
    db::items::search(&state.db, &source, &query, MAX_FOUND).await.or_internal()
}

/// `resolve_links`, for a page of a public wiki, for anyone: it may only
/// show what's public too. 404 unless the wiki is public and the page is
/// in it, out of the trash.
#[post("/api/wikis/{space}/pages/{page}/links", state: Extension<AppState>)]
pub async fn resolve_public_links(space: Uuid, page: Uuid, refs: Vec<ItemRef>) -> Result<Vec<Linked>, HttpError> {
    let found = db::items::find(&state.db, ItemRef::new(ItemKind::Page, page)).await.or_internal()?;
    let source = found
        .filter(|found| found.target.space_id == space && found.live && found.audience == Audience::Public)
        .or_not_found("no such page")?;
    db::items::resolve(&state.db, &source, &refs).await.or_internal()
}
