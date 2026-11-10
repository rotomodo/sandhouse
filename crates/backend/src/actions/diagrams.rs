//! Diagram spaces' diagrams (`api::diagrams`), which are space documents
//! (`actions::space_docs`, which MCP's file tools use), and the pointers
//! on them.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::Permission,
    diagram::{Cursor, DIAGRAM, DiagramDoc, DiagramFile, Saved, validate_title},
};

const GONE: (&str, &str) =
    ("this diagram has been moved to the trash or deleted", "no such diagram, or it (or its space) is in the trash");

/// Adds a diagram with `doc` (empty, from the app) to a diagram space, and
/// returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &DiagramDoc) -> ActionResult<Uuid> {
    let file = DiagramFile { title: title.trim().to_owned(), doc: doc.clone() };
    let value = serde_json::to_value(file).map_err(|err| ActionError::Internal(sqlx::Error::Decode(err.into())))?;
    super::space_docs::create(actor, board, space, None, &DIAGRAM, value).await
}

/// Saves the drawing, made from version `base`: `Saved::Saved` with the
/// new version, or `Saved::Merged` with what others changed since in too.
pub async fn save(actor: &Actor<'_>, board: Uuid, diagram: Uuid, base: &str, doc: &DiagramDoc) -> ActionResult<Saved> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Edit)).await?;
    doc.validate().map_err(invalid)?;
    let saved = db::diagrams::save(&actor.state.db, board, diagram, base, doc, actor.user).await?;
    saved.found(actor.say(GONE.0, GONE.1))?.map_err(invalid)
}

/// Gives the diagram a new title, leaving its drawing be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, diagram: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    super::space_docs::retitle(actor, board, diagram, &DIAGRAM, title).await
}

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
