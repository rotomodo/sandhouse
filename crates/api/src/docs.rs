//! Text edited together (`models::collab`), whichever kind it is (`DocOf`:
//! a page's body, a LaTeX file, a work item's description): its whole
//! document for an editor opening it, what's new since it last asked, and
//! its edits. Each is a space document (`backend::db::space_docs`,
//! `Topic::SpaceDoc`), the text one field or file in it (`DocOf::text_at`).
//!
//! Reading takes what reading the thing does; pushing, `Permission::Edit`
//! on it.

use dioxus::prelude::*;
use uuid::Uuid;

use models::collab::{Bytes, DocOf, DocState, Pulled, Pushed};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db,
    error::Found,
    state::AppState,
};

/// The whole document, to start editing from.
#[post("/api/boards/{board}/docs/open", user: BoardUser, state: Extension<AppState>)]
pub async fn open_doc(board: Uuid, of: DocOf) -> Result<DocState, HttpError> {
    let actor = Actor::app(&state, &user);
    let doc = space_doc_of(&state, board, of).await?;
    let state = actions::space_docs::state(&actor, board, doc, None).await?;
    Ok(DocState { state: Bytes(whole(&state)?), head: state.head })
}

/// What's come in after edit `since` (the `head` it last had).
#[post("/api/boards/{board}/docs/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_doc(board: Uuid, of: DocOf, since: i64) -> Result<Pulled, HttpError> {
    let actor = Actor::app(&state, &user);
    let doc = space_doc_of(&state, board, of).await?;
    let state = actions::space_docs::state(&actor, board, doc, Some(since)).await?;
    Ok(match state.snapshot {
        None => Pulled::Edits { edits: state.edits, head: state.head },
        Some(_) => Pulled::Whole(DocState { state: Bytes(whole(&state)?), head: state.head }),
    })
}

/// An edit (several put together is one). Safe to send again: one the
/// document already has changes nothing.
#[post("/api/boards/{board}/docs/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_doc(board: Uuid, of: DocOf, edit: Bytes) -> Result<Pushed, HttpError> {
    let actor = Actor::app(&state, &user);
    let doc = space_doc_of(&state, board, of).await?;
    actions::space_docs::push(&actor, board, doc, &edit.0).await?;
    Ok(Pushed { updated_at: chrono::Utc::now() })
}

/// The space document the text is in.
#[cfg(feature = "server")]
async fn space_doc_of(state: &AppState, board: Uuid, of: DocOf) -> Result<Uuid, HttpError> {
    Ok(match of {
        DocOf::Page(page) => page,
        DocOf::LatexFile { doc, .. } => doc,
        // A work item's body has the item's id.
        DocOf::WorkItem(number) => {
            db::work_items::id_of(&state.db, board, number).await.found_or("no such work item")?
        }
    })
}

/// A space document's snapshot and the edits after it, as one state.
#[cfg(feature = "server")]
fn whole(state: &models::space_doc::DocState) -> Result<Vec<u8>, HttpError> {
    models::space_doc::whole(state).map_err(|err| {
        tracing::error!("a stored document doesn't load: {err}");
        HttpError::new(dioxus::fullstack::StatusCode::INTERNAL_SERVER_ERROR, "internal error")
    })
}
