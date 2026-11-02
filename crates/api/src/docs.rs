//! Text edited together (`models::collab`), whichever kind it is (`DocOf`:
//! a page, a LaTeX file, a work item's description): its whole document for
//! an editor opening it, what's new since it last asked, and its edits,
//! which the server keeps in order and writes back to where the text lives
//! (`backend::db::docs`). The gateway's `Topic::Page`, `Topic::Latex` and
//! `Topic::WorkItem` say when to pull.
//!
//! Reading takes what reading the thing does; pushing, `Permission::Edit`
//! on it.

use dioxus::prelude::*;
use uuid::Uuid;

use models::collab::{Bytes, DocOf, DocState, Pulled, Pushed};

#[cfg(feature = "server")]
use crate::boards::ensure_in;
#[cfg(feature = "server")]
use models::board::Permission;
#[cfg(feature = "server")]
use backend::{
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
use axum::Extension;

/// The whole document, to start editing from.
#[post("/api/boards/{board}/docs/open", user: BoardUser, state: Extension<AppState>)]
pub async fn open_doc(board: Uuid, of: DocOf) -> Result<DocState, HttpError> {
    open(&state, user.0.id, board, of).await
}

/// What's come in after edit `since` (the `head` it last had).
#[post("/api/boards/{board}/docs/pull", user: BoardUser, state: Extension<AppState>)]
pub async fn pull_doc(board: Uuid, of: DocOf, since: i64) -> Result<Pulled, HttpError> {
    pull(&state, user.0.id, board, of, since).await
}

/// An edit (several put together is one). Safe to send again: one the
/// document already has changes nothing.
#[post("/api/boards/{board}/docs/push", user: BoardUser, state: Extension<AppState>)]
pub async fn push_doc(board: Uuid, of: DocOf, edit: Bytes) -> Result<Pushed, HttpError> {
    push(&state, user.0.id, board, of, edit).await
}

/// Who may, and what holds the text: the thing `of` names, checked for
/// `permission` (reading, if `None`).
#[cfg(feature = "server")]
async fn owner(state: &AppState, user: Uuid, board: Uuid, of: DocOf, permission: Option<Permission>) -> Result<Owner, HttpError> {
    Ok(match of {
        DocOf::Page(page) => {
            ensure_in(state, board, user, Holder::Page(page), permission).await?;
            Owner::Page { board, page }
        }
        DocOf::LatexFile { doc, file } => {
            ensure_in(state, board, user, Holder::LatexDoc(doc), permission).await?;
            Owner::LatexFile { doc, file }
        }
        DocOf::WorkItem(number) => {
            ensure_in(state, board, user, Holder::WorkItem(number), permission).await?;
            let item = db::work_items::id_of(&state.db, board, number).await.found_or("no such work item")?;
            Owner::WorkItem { board, item }
        }
    })
}

#[cfg(feature = "server")]
fn missing(of: DocOf) -> String {
    format!("no such {}", of.kind().noun())
}

/// `open_doc`, and the older per-kind ways in (`api::page_docs`, `api::latex`).
#[cfg(feature = "server")]
pub(crate) async fn open(state: &AppState, user: Uuid, board: Uuid, of: DocOf) -> Result<DocState, HttpError> {
    let owner = owner(state, user, board, of, None).await?;
    db::docs::state(&state.db, owner).await.found_or(missing(of))
}

/// `pull_doc`, and the older ways in.
#[cfg(feature = "server")]
pub(crate) async fn pull(state: &AppState, user: Uuid, board: Uuid, of: DocOf, since: i64) -> Result<Pulled, HttpError> {
    let owner = owner(state, user, board, of, None).await?;
    db::docs::pull(&state.db, owner, since).await.found_or(missing(of))
}

/// `push_doc`, and the older ways in.
#[cfg(feature = "server")]
pub(crate) async fn push(state: &AppState, user: Uuid, board: Uuid, of: DocOf, edit: Bytes) -> Result<Pushed, HttpError> {
    let owner = owner(state, user, board, of, Some(Permission::Edit)).await?;
    match db::docs::push(&state.db, owner, user, &edit.0).await.or_internal()? {
        Push::Kept(pushed) => Ok(pushed),
        Push::Gone => None.or_not_found(format!("{}, or it's in the trash", missing(of))),
        Push::Refused(why) => Err(bad_request(why)),
    }
}
