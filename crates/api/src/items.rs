//! Links between things on boards (`models::item`): looking up a text's
//! links and embeds for whoever's reading it, finding things to link to,
//! and saying what a change of who can see a space would hide.
//!
//! Each look-up takes the *source*, the item whose text has the links, and
//! checks the reader may see it, as opening it would; what its links show
//! then follows from the source (`backend::db::items`). Public sources
//! have their own, for anyone.
//!
//! Also the public pages' diagrams, presentations and decks, and whether
//! something is public and where (`public_item`), for anyone.

use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    item::{HiddenLinks, ItemRef, LinkTarget, Linked, PublicDeck, PublicDiagram, PublicPresentation},
    space::Visibility,
};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::BoardUser,
    db::{self, items::Found as FoundItem, spaces::Holder},
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use models::item::{Audience, ItemKind, MAX_FOUND, clean_query};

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
        ItemKind::Latex => Holder::LatexDoc(source.id),
    };
    ensure_in(state, board, user, holder, None).await?;
    Ok(found)
}

/// What each of `refs`, the links in `source`'s text, shows to whoever's
/// reading it: its target, or nothing if it's gone or no longer visible;
/// and for `embeds`, those shown in place, a preview.
#[post("/api/boards/{board}/links", user: BoardUser, state: Extension<AppState>)]
pub async fn resolve_links(
    board: Uuid,
    source: ItemRef,
    refs: Vec<ItemRef>,
    embeds: Vec<ItemRef>,
) -> Result<Vec<Linked>, HttpError> {
    let source = source_on(&state, board, user.0.id, source).await?;
    db::items::resolve(&state.db, &source, &refs, &embeds).await.or_internal()
}

/// Things `source` could link to or embed, for the `/link` and `/embed`
/// picker: on its board, or public on another board you're on; out of the
/// trash, at least as visible as it is, with `query` in the title (or the
/// latest, for none).
#[post("/api/boards/{board}/links/find", user: BoardUser, state: Extension<AppState>)]
pub async fn find_link_targets(board: Uuid, source: ItemRef, query: String) -> Result<Vec<LinkTarget>, HttpError> {
    let source = source_on(&state, board, user.0.id, source).await?;
    db::items::search(&state.db, &source, user.0.id, &clean_query(&query), MAX_FOUND).await.or_internal()
}

/// `resolve_links`, for something public (a public wiki's page, a public
/// deck's cards, a public presentation's slides), for anyone: it may only
/// show what's public too. 404 unless `source` is in a public space, out
/// of the trash.
#[post("/api/public/links", state: Extension<AppState>)]
pub async fn resolve_public_links(
    source: ItemRef,
    refs: Vec<ItemRef>,
    embeds: Vec<ItemRef>,
) -> Result<Vec<Linked>, HttpError> {
    let found = db::items::find(&state.db, source).await.or_internal()?;
    let source = found.filter(|found| found.live && found.audience == Audience::Public).or_not_found("no such page")?;
    db::items::resolve(&state.db, &source, &refs, &embeds).await.or_internal()
}

/// `item`, if it's public (in a public space, out of the trash), for
/// anyone: where its public page is, for someone who opened its address
/// on a board they aren't on. 404 otherwise, as if it weren't there.
#[post("/api/public/item", state: Extension<AppState>)]
pub async fn public_item(item: ItemRef) -> Result<LinkTarget, HttpError> {
    let found = db::items::find(&state.db, item).await.or_internal()?;
    found
        .filter(|found| found.live && found.audience == Audience::Public)
        .map(|found| found.target)
        .or_not_found("no such page")
}

/// What changing who sees `space` `to` that would hide (`HiddenLinks`):
/// texts elsewhere whose links and embeds of what's in it would say "no
/// longer visible". For the space's settings to warn before it's made. A
/// list of members counts you in, as setting it does.
#[post("/api/boards/{board}/spaces/{space}/hidden-links", user: BoardUser, state: Extension<AppState>)]
pub async fn hidden_links(board: Uuid, space: Uuid, to: Visibility) -> Result<HiddenLinks, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let now = match to {
        Visibility::Public => Audience::Public,
        Visibility::Board => Audience::Board(board),
        Visibility::Members(mut members) => {
            members.push(user.0.id);
            Audience::members(board, members)
        }
        Visibility::Private => Audience::Private { board, owner: user.0.id },
    };
    db::items::hidden_by(&state.db, board, space, &now).await.or_internal()
}

/// A diagram in a public space, for anyone. 404 otherwise, as for one that
/// isn't there.
#[get("/api/public/diagrams/{diagram}", state: Extension<AppState>)]
pub async fn public_diagram(diagram: Uuid) -> Result<PublicDiagram, HttpError> {
    db::items::public_diagram(&state.db, diagram).await.found_or("no such diagram")
}

/// A presentation in a public space, for anyone.
#[get("/api/public/presentations/{presentation}", state: Extension<AppState>)]
pub async fn public_presentation(presentation: Uuid) -> Result<PublicPresentation, HttpError> {
    db::items::public_presentation(&state.db, presentation).await.found_or("no such presentation")
}

/// A deck in a public space, for anyone: its cards, without anyone's
/// progress.
#[get("/api/public/decks/{deck}", state: Extension<AppState>)]
pub async fn public_deck(deck: Uuid) -> Result<PublicDeck, HttpError> {
    db::items::public_deck(&state.db, deck).await.found_or("no such deck")
}
