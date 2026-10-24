//! Diagram spaces: diagrams, drawn together. Any member can look at them;
//! collaborators and up add, draw on, rename and copy them; editors and up
//! trash, put back and delete them for good.
//!
//! Saves are of the whole drawing over the version they started from; if
//! someone saved in between, the save comes back with theirs to merge with
//! (`models::diagram::DiagramDoc::merge`) and try again.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::diagram::{Diagram, DiagramDoc, DiagramSummary, Saved, TrashedDiagram};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_in, ensure_member},
    models::{board::Permission, diagram::validate_title, space::SpaceKind},
    server::{
        auth::session::CurrentUser,
        db::{self, spaces::Holder},
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// A diagram space's diagrams, each with its drawing for a thumbnail.
#[get("/api/boards/{board}/spaces/{space}/diagrams", user: CurrentUser, state: Extension<AppState>)]
pub async fn diagram_space(board: Uuid, space: Uuid) -> Result<Vec<DiagramSummary>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let found = db::spaces::find(&state.db, board, space).await.or_internal()?;
    let live = found.is_some_and(|(found, trashed_at)| found.kind == SpaceKind::Diagram && trashed_at.is_none());
    live.or_not_found("no such diagram space, or it's in the trash")?;
    db::diagrams::list(&state.db, board, space).await.or_internal()
}

/// Adds an empty diagram to a diagram space, after the others, and returns
/// its id. With no title, it's "Untitled diagram".
#[post("/api/boards/{board}/spaces/{space}/diagrams", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_diagram(board: Uuid, space: Uuid, title: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Space(space), Some(Permission::Edit)).await?;
    let title = match title.trim() {
        "" => "Untitled diagram",
        typed => typed,
    };
    validate_title(title).map_err(bad_request)?;
    let id = db::diagrams::create(&state.db, board, space, user.0.id, title, &DiagramDoc::default()).await.or_internal()?;
    id.or_not_found("no such diagram space, or it's in the trash")
}

/// A diagram, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/diagrams/{diagram}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_diagram(board: Uuid, diagram: Uuid) -> Result<Diagram, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), None).await?;
    let found = db::diagrams::find(&state.db, board, diagram).await.or_internal()?;
    found.or_not_found("no such diagram")
}

/// A diagram's version, so the editor can tell when someone else saved.
#[get("/api/boards/{board}/diagrams/{diagram}/version", user: CurrentUser, state: Extension<AppState>)]
pub async fn diagram_version(board: Uuid, diagram: Uuid) -> Result<i32, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), None).await?;
    let found = db::diagrams::version(&state.db, board, diagram).await.or_internal()?;
    found.or_not_found("no such diagram")
}

/// Saves the drawing over version `base`: `Saved::Saved` with the new
/// version, or `Saved::Behind` with someone else's newer one.
#[post("/api/boards/{board}/diagrams/{diagram}", user: CurrentUser, state: Extension<AppState>)]
pub async fn save_diagram(board: Uuid, diagram: Uuid, base: i32, doc: DiagramDoc) -> Result<Saved, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Edit)).await?;
    doc.validate().map_err(bad_request)?;
    let saved = db::diagrams::save(&state.db, board, diagram, base, &doc, user.0.id).await.or_internal()?;
    saved.or_not_found("this diagram has been moved to the trash or deleted")
}

#[post("/api/boards/{board}/diagrams/{diagram}/rename", user: CurrentUser, state: Extension<AppState>)]
pub async fn rename_diagram(board: Uuid, diagram: Uuid, title: String) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(bad_request)?;
    let renamed = db::diagrams::rename(&state.db, board, diagram, title).await.or_internal()?;
    renamed.or_not_found("this diagram has been moved to the trash or deleted")
}

/// Copies a diagram, and returns the copy's id.
#[post("/api/boards/{board}/diagrams/{diagram}/duplicate", user: CurrentUser, state: Extension<AppState>)]
pub async fn duplicate_diagram(board: Uuid, diagram: Uuid) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Edit)).await?;
    let copy = db::diagrams::duplicate(&state.db, board, diagram, user.0.id).await.or_internal()?;
    copy.or_not_found("this diagram has been moved to the trash or deleted")
}

#[post("/api/boards/{board}/diagrams/{diagram}/trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trash_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Delete)).await?;
    let trashed = db::diagrams::trash(&state.db, board, diagram, user.0.id).await.or_internal()?;
    trashed.or_not_found("no such diagram, or it's in the trash already")
}

/// The diagrams in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/diagrams-trash", user: CurrentUser, state: Extension<AppState>)]
pub async fn trashed_diagrams(board: Uuid) -> Result<Vec<TrashedDiagram>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::diagrams::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/diagrams/{diagram}/restore", user: CurrentUser, state: Extension<AppState>)]
pub async fn restore_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Delete)).await?;
    let restored = db::diagrams::restore(&state.db, board, diagram).await.or_internal()?;
    restored.or_not_found("no such diagram in the trash")
}

#[post("/api/boards/{board}/diagrams/{diagram}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Delete)).await?;
    let deleted = db::diagrams::delete(&state.db, board, diagram).await.or_internal()?;
    deleted.or_not_found("no such diagram in the trash")
}
