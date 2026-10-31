//! Slide spaces' presentations (`api::slides`, and MCP's presentation
//! tools: `create_presentation`, `update_presentation`, and the ones in
//! `mcp::tools::docs`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    slides::{Saved, SlideDoc, validate_title},
};
use crate::db::{self, spaces::Holder};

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

/// Gives the presentation a new title, leaving its slides be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, presentation: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    db::presentations::rename(&actor.state.db, board, presentation, title).await?.found(actor.say(
        "this presentation has been moved to the trash or deleted",
        "no such presentation, or it (or its space) is in the trash",
    ))
}

/// Copies a presentation, after the others in its space, and returns the
/// copy's id.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Edit)).await?;
    db::presentations::duplicate(&actor.state.db, board, presentation, actor.user).await?.found(actor.say(
        "this presentation has been moved to the trash or deleted",
        "no such presentation, or it (or its space) is in the trash",
    ))
}

/// Moves a presentation to the trash, ending it if it's being presented.
pub async fn trash(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Delete)).await?;
    db::presentations::trash(&actor.state.db, board, presentation, actor.user)
        .await?
        .found("no such presentation, or it's in the trash already".into())?;
    actor.state.presenting.end(presentation);
    Ok(())
}

/// Takes a presentation out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Delete)).await?;
    db::presentations::restore(&actor.state.db, board, presentation)
        .await?
        .found("no such presentation in the trash".into())
}
