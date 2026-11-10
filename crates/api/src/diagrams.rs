//! Diagram spaces: diagrams, drawn together on the device (`api::sync`);
//! here, where everyone's pointer is on them.

use dioxus::prelude::*;
use uuid::Uuid;

use models::diagram::Cursor;

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::BoardUser,
    state::AppState,
};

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
