//! The pointers on diagrams (`api::diagrams`), which are space documents
//! like any other (`actions::sync`, `actions::space_docs`).

use uuid::Uuid;

use super::{ActionResult, Actor, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::diagram::Cursor;

/// Says where their pointer is on a diagram they can see, for the others
/// there (`Topic::DiagramCursors`).
pub async fn point(actor: &Actor<'_>, board: Uuid, diagram: Uuid, x: f64, y: f64) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Read).await?;
    Cursor::validate(x, y).map_err(invalid)?;
    Ok(db::diagrams::point(&actor.state.db, diagram, actor.user, x, y).await?)
}

/// Takes their pointer off a diagram, as they leave it.
pub async fn unpoint(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Read).await?;
    Ok(db::diagrams::unpoint(&actor.state.db, diagram, actor.user).await?)
}

/// Where everyone else's pointer is on a diagram.
pub async fn cursors(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<Vec<Cursor>> {
    actor.within(board, Holder::Diagram(diagram), Need::Read).await?;
    Ok(db::diagrams::cursors(&actor.state.db, diagram, actor.user).await?)
}
