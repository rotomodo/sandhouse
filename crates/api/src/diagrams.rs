//! Diagram spaces: diagrams, drawn together. Any member can look at them;
//! collaborators and up add, draw on, rename and copy them; editors and up
//! trash, put back and delete them for good.
//!
//! Saves are of the whole drawing over the version they started from; if
//! someone saved in between, the save comes back with theirs to merge with
//! (`models::diagram::DiagramDoc::merge`) and try again.

use dioxus::prelude::*;
use uuid::Uuid;

use models::diagram::{Cursor, Diagram, DiagramDoc, DiagramSummary, Saved, TrashedDiagram};

#[cfg(feature = "server")]
use crate::boards::{ensure_in, ensure_member};
#[cfg(feature = "server")]
use models::{board::Permission, space::SpaceKind};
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

/// A diagram space's diagrams, each with its drawing for a thumbnail.
#[get("/api/boards/{board}/spaces/{space}/diagrams", user: BoardUser, state: Extension<AppState>)]
pub async fn diagram_space(board: Uuid, space: Uuid) -> Result<Vec<DiagramSummary>, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Space(space), None).await?;
    let found = db::spaces::find(&state.db, board, space).await.or_internal()?;
    let live = found.is_some_and(|(found, trashed_at)| found.kind == SpaceKind::Diagram && trashed_at.is_none());
    live.or_not_found("no such diagram space, or it's in the trash")?;
    db::diagrams::list(&state.db, board, space).await.or_internal()
}

/// Adds an empty diagram to a diagram space, after the others, and returns
/// its id. With no title, it's "Untitled diagram".
#[post("/api/boards/{board}/spaces/{space}/diagrams", user: BoardUser, state: Extension<AppState>)]
pub async fn create_diagram(board: Uuid, space: Uuid, title: String) -> Result<Uuid, HttpError> {
    let title = match title.trim() {
        "" => "Untitled diagram",
        typed => typed,
    };
    Ok(actions::diagrams::create(&Actor::app(&state, &user), board, space, title, &DiagramDoc::default()).await?)
}

/// A diagram, in the trash or not (`trashed_at` says).
#[get("/api/boards/{board}/diagrams/{diagram}", user: BoardUser, state: Extension<AppState>)]
pub async fn get_diagram(board: Uuid, diagram: Uuid) -> Result<Diagram, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), None).await?;
    db::diagrams::find(&state.db, board, diagram).await.found_or("no such diagram")
}

/// A diagram's version, so the editor can tell when someone else saved.
#[get("/api/boards/{board}/diagrams/{diagram}/version", user: BoardUser, state: Extension<AppState>)]
pub async fn diagram_version(board: Uuid, diagram: Uuid) -> Result<i32, HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), None).await?;
    db::diagrams::version(&state.db, board, diagram).await.found_or("no such diagram")
}

/// Saves the drawing over version `base`: `Saved::Saved` with the new
/// version, or `Saved::Behind` with someone else's newer one.
#[post("/api/boards/{board}/diagrams/{diagram}", user: BoardUser, state: Extension<AppState>)]
pub async fn save_diagram(board: Uuid, diagram: Uuid, base: i32, doc: DiagramDoc) -> Result<Saved, HttpError> {
    Ok(actions::diagrams::save(&Actor::app(&state, &user), board, diagram, base, &doc).await?)
}

#[post("/api/boards/{board}/diagrams/{diagram}/rename", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_diagram(board: Uuid, diagram: Uuid, title: String) -> Result<(), HttpError> {
    Ok(actions::diagrams::rename(&Actor::app(&state, &user), board, diagram, &title).await?)
}

/// Copies a diagram, and returns the copy's id.
#[post("/api/boards/{board}/diagrams/{diagram}/duplicate", user: BoardUser, state: Extension<AppState>)]
pub async fn duplicate_diagram(board: Uuid, diagram: Uuid) -> Result<Uuid, HttpError> {
    Ok(actions::diagrams::duplicate(&Actor::app(&state, &user), board, diagram).await?)
}

#[post("/api/boards/{board}/diagrams/{diagram}/trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trash_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    Ok(actions::diagrams::trash(&Actor::app(&state, &user), board, diagram).await?)
}

/// The diagrams in the board's trash, most recently trashed first.
#[get("/api/boards/{board}/diagrams-trash", user: BoardUser, state: Extension<AppState>)]
pub async fn trashed_diagrams(board: Uuid) -> Result<Vec<TrashedDiagram>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::diagrams::trashed(&state.db, board, user.0.id).await.or_internal()
}

#[post("/api/boards/{board}/diagrams/{diagram}/restore", user: BoardUser, state: Extension<AppState>)]
pub async fn restore_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    Ok(actions::diagrams::restore(&Actor::app(&state, &user), board, diagram).await?)
}

#[post("/api/boards/{board}/diagrams/{diagram}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    ensure_in(&state, board, user.0.id, Holder::Diagram(diagram), Some(Permission::Delete)).await?;
    db::diagrams::delete(&state.db, board, diagram).await.found_or("no such diagram in the trash")
}

/// Says where your pointer is on the diagram, for the others drawing on
/// it; the editor sends it at most every `CURSOR_EVERY_MS` while it moves.
#[post("/api/boards/{board}/diagrams/{diagram}/cursor", user: BoardUser, state: Extension<AppState>)]
pub async fn point_on_diagram(board: Uuid, diagram: Uuid, x: f64, y: f64) -> Result<(), HttpError> {
    Ok(actions::diagrams::point(&Actor::app(&state, &user), board, diagram, x, y).await?)
}

/// Takes your pointer off the diagram, as you leave it.
#[post("/api/boards/{board}/diagrams/{diagram}/cursor/off", user: BoardUser, state: Extension<AppState>)]
pub async fn leave_diagram(board: Uuid, diagram: Uuid) -> Result<(), HttpError> {
    Ok(actions::diagrams::unpoint(&Actor::app(&state, &user), board, diagram).await?)
}

/// Where everyone else's pointer is on the diagram.
#[get("/api/boards/{board}/diagrams/{diagram}/cursors", user: BoardUser, state: Extension<AppState>)]
pub async fn diagram_cursors(board: Uuid, diagram: Uuid) -> Result<Vec<Cursor>, HttpError> {
    Ok(actions::diagrams::cursors(&Actor::app(&state, &user), board, diagram).await?)
}
