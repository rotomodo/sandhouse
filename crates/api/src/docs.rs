//! Text edited together (`models::collab`), whichever kind it is (`DocOf`:
//! a page's body, a LaTeX file, a work item's description): its whole
//! document for an editor opening it, what's new since it last asked, and
//! its edits. Pages and LaTeX documents are space documents
//! (`backend::db::space_docs`, `Topic::SpaceDoc`), the text one field or
//! file in them (`DocOf::text_at`); a work item's description is a
//! document of its own (`backend::db::docs`, `Topic::WorkItem`).
//!
//! Reading takes what reading the thing does; pushing, `Permission::Edit`
//! on it.

use dioxus::prelude::*;
use uuid::Uuid;

use models::collab::{Bytes, DocOf, DocState, Pulled, Pushed};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db::{
        self,
        docs::{Owner, Push},
        spaces::Holder,
    },
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use models::board::Permission;

/// The whole document, to start editing from.
#[post("/api/boards/{board}/docs/open", user: BoardUser, state: Extension<AppState>)]
pub async fn open_doc(board: Uuid, of: DocOf) -> Result<DocState, HttpError> {
    let actor = Actor::app(&state, &user);
    match space_doc_of(of) {
        Some(doc) => {
            let state = actions::space_docs::state(&actor, board, doc, None).await?;
            Ok(DocState { state: Bytes(whole(&state)?), head: state.head })
        }
        None => {
            let owner = owner(&state, user.0.id, board, of, None).await?;
            db::docs::state(&state.db, owner).await.found_or(missing(of))
        }
    }
}

/// What's come in after edit `since` (the `head` it last had).
#[post("/api/boards/{board}/docs/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_doc(board: Uuid, of: DocOf, since: i64) -> Result<Pulled, HttpError> {
    let actor = Actor::app(&state, &user);
    match space_doc_of(of) {
        Some(doc) => {
            let state = actions::space_docs::state(&actor, board, doc, Some(since)).await?;
            Ok(match state.snapshot {
                None => Pulled::Edits { edits: state.edits, head: state.head },
                Some(_) => Pulled::Whole(DocState { state: Bytes(whole(&state)?), head: state.head }),
            })
        }
        None => {
            let owner = owner(&state, user.0.id, board, of, None).await?;
            db::docs::pull(&state.db, owner, since).await.found_or(missing(of))
        }
    }
}

/// An edit (several put together is one). Safe to send again: one the
/// document already has changes nothing.
#[post("/api/boards/{board}/docs/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_doc(board: Uuid, of: DocOf, edit: Bytes) -> Result<Pushed, HttpError> {
    let actor = Actor::app(&state, &user);
    match space_doc_of(of) {
        Some(doc) => {
            actions::space_docs::push(&actor, board, doc, &edit.0).await?;
            Ok(Pushed { updated_at: chrono::Utc::now() })
        }
        None => {
            let owner = owner(&state, user.0.id, board, of, Some(Permission::Edit)).await?;
            match db::docs::push(&state.db, owner, user.0.id, &edit.0).await.or_internal()? {
                Push::Kept(pushed) => Ok(pushed),
                Push::Gone => None.or_not_found(format!("{}, or it's in the trash", missing(of))),
                Push::Refused(why) => Err(bad_request(why)),
            }
        }
    }
}

/// The space document the text is in, for texts that are in one.
#[cfg(feature = "server")]
fn space_doc_of(of: DocOf) -> Option<Uuid> {
    match of {
        DocOf::Page(page) => Some(page),
        DocOf::LatexFile { doc, .. } => Some(doc),
        DocOf::WorkItem(_) => None,
    }
}

/// A space document's snapshot and the edits after it, as one state.
#[cfg(feature = "server")]
fn whole(state: &models::space_doc::DocState) -> Result<Vec<u8>, HttpError> {
    models::space_doc::whole(state).map_err(|err| {
        tracing::error!("a stored document doesn't load: {err}");
        HttpError::new(dioxus::fullstack::StatusCode::INTERNAL_SERVER_ERROR, "internal error")
    })
}

/// Who may, and what holds the text: a work item's description, checked
/// for `permission` (reading, if `None`).
#[cfg(feature = "server")]
async fn owner(
    state: &AppState,
    user: Uuid,
    board: Uuid,
    of: DocOf,
    permission: Option<Permission>,
) -> Result<Owner, HttpError> {
    let DocOf::WorkItem(number) = of else {
        return Err(bad_request("that isn't a work item".into()));
    };
    ensure_in(state, board, user, Holder::WorkItem(number), permission).await?;
    let item = db::work_items::id_of(&state.db, board, number).await.found_or("no such work item")?;
    Ok(Owner::WorkItem { board, item })
}

#[cfg(feature = "server")]
fn missing(of: DocOf) -> String {
    format!("no such {}", of.kind().noun())
}
