//! Slide spaces' presentations (`api::slides`, MCP's `create_presentation`
//! and `update_presentation`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use crate::{
    models::{
        board::Permission,
        slides::{Saved, SlideDoc, validate_title},
    },
    server::db::{self, spaces::Holder},
};

/// Adds a presentation with `doc` to a slide space, after the others, and
/// returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &SlideDoc) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    doc.validate().map_err(invalid)?;
    db::presentations::create(&actor.state.db, board, space, actor.user, title, doc)
        .await?
        .found(actor.say("no such slide space, or it's in the trash", "that slide space is gone or in the trash"))
}

/// Saves the slides over version `base`: `Saved::Saved` with the new
/// version, or `Saved::Behind` with someone else's newer one.
pub async fn save(actor: &Actor<'_>, board: Uuid, presentation: Uuid, base: i32, doc: &SlideDoc) -> ActionResult<Saved> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Edit)).await?;
    doc.validate().map_err(invalid)?;
    db::presentations::save(&actor.state.db, board, presentation, base, doc, actor.user).await?.found(actor.say(
        "this presentation has been moved to the trash or deleted",
        "no such presentation, or it (or its space) is in the trash",
    ))
}
