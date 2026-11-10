//! Diagram spaces' diagrams (`api::diagrams`), which are space documents
//! written on the device (`actions::sync`; MCP's file tools use
//! `actions::space_docs`): copying them, the trash, and the pointers on
//! them.

use uuid::Uuid;

use super::{ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::Permission,
    diagram::{Cursor, DIAGRAM},
};

/// Copies a diagram into its space, and returns the copy's id.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<Uuid> {
    actor.within(board, Holder::Diagram(diagram), Need::Read).await?;
    super::space_docs::duplicate(actor, board, diagram).await
}

/// Moves a diagram to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Delete)).await?;
    db::space_docs::trash(&actor.state.db, board, diagram, &DIAGRAM, actor.user)
        .await?
        .found("no such diagram, or it's in the trash already".into())
}

/// Takes a diagram out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Delete)).await?;
    db::space_docs::restore(&actor.state.db, board, diagram, &DIAGRAM)
        .await?
        .found("no such diagram in the trash".into())
}

/// Deletes a diagram in the trash for good.
pub async fn delete(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Delete)).await?;
    db::space_docs::delete(&actor.state.db, board, diagram, &DIAGRAM)
        .await?
        .found("no such diagram in the trash".into())
}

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
