//! Diagram spaces' diagrams (`api::diagrams`, and MCP's diagram tools:
//! `create_diagram`, `update_diagram`, and the ones in `mcp::tools::docs`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    diagram::{DiagramDoc, Saved, validate_title},
};
use crate::db::{self, spaces::Holder};

/// Adds a diagram with `doc` (empty, from the app) to a diagram space,
/// after the others, and returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &DiagramDoc) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    doc.validate().map_err(invalid)?;
    db::diagrams::create(&actor.state.db, board, space, actor.user, title, doc)
        .await?
        .found(actor.say("no such diagram space, or it's in the trash", "that diagram space is gone or in the trash"))
}

/// Saves the drawing over version `base`: `Saved::Saved` with the new
/// version, or `Saved::Behind` with someone else's newer one.
pub async fn save(actor: &Actor<'_>, board: Uuid, diagram: Uuid, base: i32, doc: &DiagramDoc) -> ActionResult<Saved> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Edit)).await?;
    doc.validate().map_err(invalid)?;
    db::diagrams::save(&actor.state.db, board, diagram, base, doc, actor.user).await?.found(actor.say(
        "this diagram has been moved to the trash or deleted",
        "no such diagram, or it (or its space) is in the trash",
    ))
}

/// Gives the diagram a new title, leaving its drawing be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, diagram: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    db::diagrams::rename(&actor.state.db, board, diagram, title).await?.found(actor.say(
        "this diagram has been moved to the trash or deleted",
        "no such diagram, or it (or its space) is in the trash",
    ))
}

/// Copies a diagram, after the others in its space, and returns the copy's
/// id.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Edit)).await?;
    db::diagrams::duplicate(&actor.state.db, board, diagram, actor.user).await?.found(actor.say(
        "this diagram has been moved to the trash or deleted",
        "no such diagram, or it (or its space) is in the trash",
    ))
}

/// Moves a diagram to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Delete)).await?;
    db::diagrams::trash(&actor.state.db, board, diagram, actor.user)
        .await?
        .found("no such diagram, or it's in the trash already".into())
}

/// Takes a diagram out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, diagram: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Diagram(diagram), Need::Write(Permission::Delete)).await?;
    db::diagrams::restore(&actor.state.db, board, diagram).await?.found("no such diagram in the trash".into())
}
