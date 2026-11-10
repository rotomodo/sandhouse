//! Diagram spaces: diagrams, drawn together on the device (`api::sync`);
//! here, what the server does with them: copying, the trash, and where
//! everyone's pointer is. Any member can look at them; collaborators and
//! up copy them; editors and up trash, put back and delete them for good.

use dioxus::prelude::*;
use uuid::Uuid;

use models::diagram::{Cursor, TrashedDiagram};

#[cfg(feature = "server")]
use crate::boards::ensure_member;
#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    db,
    error::OrInternal,
    state::AppState,
};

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
    Ok(actions::diagrams::delete(&Actor::app(&state, &user), board, diagram).await?)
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
