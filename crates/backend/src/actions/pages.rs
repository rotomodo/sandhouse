//! A board's pages (`api::pages`, MCP's `create_page`, `update_page` and
//! `trash_page`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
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
