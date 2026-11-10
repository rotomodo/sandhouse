//! Slide spaces' presentations (`api::slides`), which are space
//! documents written on the device (`actions::sync`; MCP's file tools use
//! `actions::space_docs`): copying them, and the trash.

use uuid::Uuid;

use super::{ActionResult, Actor, Found, Need};
use crate::db::{self, spaces::Holder};
use models::{board::Permission, slides::PRESENTATION};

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
