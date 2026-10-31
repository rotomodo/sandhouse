//! A board's pages (`api::pages`, and MCP's page tools: `create_page`,
//! `update_page`, `trash_page`, `duplicate_page`, `move_page`,
//! `restore_page`, `restore_revision`).

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use models::{
    board::Permission,
    page::{Page, Saved},
};
use crate::db::{self, spaces::Holder};

/// Adds a page to `space`, under `parent` if given, with `body` (the app
/// adds them empty), and returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, parent: Option<Uuid>, title: &str, body: &str) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let title = title.trim();
    Page::validate(title, body).map_err(invalid)?;
    let id = db::pages::create(db, board, space, parent, actor.user, title).await?.found(actor.say(
        "no such space, or page to put it under",
        "parent_id isn't a page in that space, or it's in the trash",
    ))?;
    if !body.is_empty() {
        db::pages::save(db, board, id, actor.user, title, body).await?;
    }
    Ok(id)
}

/// Saves the title and body (a revision in the caller's name). With
/// `base`, only over that version: if someone saved since, it comes back
/// as `Saved::Behind` with theirs (see `db::pages::save_over`). Without,
/// whatever's there is replaced.
pub async fn save(actor: &Actor<'_>, board: Uuid, page: Uuid, base: Option<i32>, title: &str, body: &str) -> ActionResult<Saved> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let title = title.trim();
    Page::validate(title, body).map_err(invalid)?;
    let gone = || {
        actor.say("this page has been moved to the trash or deleted", "that page has been moved to the trash or deleted")
    };
    if let Some(base) = base {
        return db::pages::save_over(db, board, page, actor.user, base, title, body).await?.found(gone());
    }
    db::pages::save(db, board, page, actor.user, title, body).await?.found(gone())?;
    let page = db::pages::find(db, board, page).await?.found(actor.say("no such page", "no such page on this board"))?;
    Ok(Saved::Saved { page })
}

/// Moves the page, with every page under it, to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Delete)).await?;
    db::pages::trash(&actor.state.db, board, page, actor.user)
        .await?
        .found(actor.say("no such page", "no such page, or it's in the trash already"))
}

/// Copies the page, with every page under it, right after it, and returns
/// the copy's id.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    db::pages::duplicate(&actor.state.db, board, page, actor.user)
        .await?
        .found(actor.say("no such page", "no such page on this board, or it's in the trash"))
}

/// Moves the page, with every page under it, within its space: under
/// `parent` (or to the top), just before page `before` there, or last if
/// that's `None`.
pub async fn place(actor: &Actor<'_>, board: Uuid, page: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    if db::pages::place(&actor.state.db, board, page, parent, before).await? {
        return Ok(());
    }
    Err(ActionError::BadRequest(
        actor
            .say(
                "it can't go there: it or the page it was going in is gone or in the trash, or that page is inside it",
                "it can't go there: the page or parent_id is gone or in the trash, parent_id isn't a page in the same space, \
                 or parent_id is the page itself or one under it",
            )
            .into_owned(),
    ))
}

/// Takes the page out of the trash, with the pages that went in with it.
pub async fn restore(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Delete)).await?;
    db::pages::restore(&actor.state.db, board, page)
        .await?
        .found(actor.say("no such page in the trash", "no such page in the board's trash"))
}

/// Puts the page back to what `revision` said, as a new revision in the
/// caller's name, so nothing after it is lost.
pub async fn restore_revision(actor: &Actor<'_>, board: Uuid, page: Uuid, revision: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    db::pages::restore_revision(&actor.state.db, board, page, revision, actor.user).await?.found(actor.say(
        "no such revision, or the page is in the trash",
        "no such revision of that page (see page_history), or the page is in the trash",
    ))
}
