//! Diagram spaces' diagrams (`api::diagrams`, MCP's `create_diagram` and
//! `update_diagram`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use crate::{
    models::{
        board::Permission,
        diagram::{DiagramDoc, Saved, validate_title},
    },
    server::db::{self, spaces::Holder},
};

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
