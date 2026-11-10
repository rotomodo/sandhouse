//! Slide spaces' presentations (`api::slides`), which are space
//! documents (`actions::space_docs`, which MCP's file tools use).

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::Permission,
    slides::{PRESENTATION, PresentationFile, Saved, SlideDoc, validate_title},
};

const GONE: (&str, &str) = (
    "this presentation has been moved to the trash or deleted",
    "no such presentation, or it (or its space) is in the trash",
);

/// Adds a presentation with `doc` to a slide space, and returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str, doc: &SlideDoc) -> ActionResult<Uuid> {
    let file = PresentationFile { title: title.trim().to_owned(), doc: doc.clone() };
    let value = serde_json::to_value(file).map_err(|err| ActionError::Internal(sqlx::Error::Decode(err.into())))?;
    super::space_docs::create(actor, board, space, None, &PRESENTATION, value).await
}

/// Saves the slides, made from version `base`: `Saved::Saved` with the new
/// version, or `Saved::Merged` with what others changed since in too.
pub async fn save(
    actor: &Actor<'_>,
    board: Uuid,
    presentation: Uuid,
    base: &str,
    doc: &SlideDoc,
) -> ActionResult<Saved> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Edit)).await?;
    doc.validate().map_err(invalid)?;
    let saved = db::presentations::save(&actor.state.db, board, presentation, base, doc, actor.user).await?;
    saved.found(actor.say(GONE.0, GONE.1))?.map_err(invalid)
}

/// Gives the presentation a new title, leaving its slides be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, presentation: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    validate_title(title).map_err(invalid)?;
    super::space_docs::retitle(actor, board, presentation, &PRESENTATION, title).await
}

/// Copies a presentation into its space, and returns the copy's id.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<Uuid> {
    actor.within(board, Holder::Presentation(presentation), Need::Read).await?;
    super::space_docs::duplicate(actor, board, presentation).await
}

/// Moves a presentation to the trash, ending it if it's being presented.
pub async fn trash(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Delete)).await?;
    db::space_docs::trash(&actor.state.db, board, presentation, &PRESENTATION, actor.user)
        .await?
        .found("no such presentation, or it's in the trash already".into())?;
    actor.state.presenting.end(presentation);
    Ok(())
}

/// Takes a presentation out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Delete)).await?;
    db::space_docs::restore(&actor.state.db, board, presentation, &PRESENTATION)
        .await?
        .found("no such presentation in the trash".into())
}

/// Deletes a presentation in the trash for good.
pub async fn delete(actor: &Actor<'_>, board: Uuid, presentation: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Presentation(presentation), Need::Write(Permission::Delete)).await?;
    db::space_docs::delete(&actor.state.db, board, presentation, &PRESENTATION)
        .await?
        .found("no such presentation in the trash".into())
}
