//! A board's pages beyond what the device does to their documents
//! (`actions::sync`): MCP makes them from templates here (the app fills a
//! template in itself), and copies, puts back, deletes and restores
//! revisions of them. MCP writes them as `.smd` files through
//! `actions::space_docs`. Pages are space documents (`db::pages`). Who may
//! see a page is who may see its space.

use uuid::Uuid;

use super::{ActionResult, Actor, Found, Need};
use crate::db::{self, spaces::Holder};
use chrono::{NaiveDateTime, Utc};
use models::{board::Permission, user::PublicUser};

/// A new page made from `template` (any page they can read on the board,
/// usually one marked as a template), with copies of the pages under it,
/// in `space` under `parent` if given; returns its id. Its placeholders
/// are filled in for `at`, the caller's local time if the app sent it
/// (`{{date}}`, `{{time}}`), or now in UTC, and with their name (`{{me}}`).
pub async fn create_from_template(
    actor: &Actor<'_>,
    board: Uuid,
    template: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    at: Option<NaiveDateTime>,
) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Page(template), Need::Read).await?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let me = db::users::find_by_id(db, actor.user).await?.map(PublicUser::from);
    let me = me.as_ref().map_or("someone", PublicUser::display_name);
    let fill = models::page::TemplateFill::at(at.unwrap_or_else(|| Utc::now().naive_utc()), me);
    db::pages::create_from_template(db, board, template, space, parent, actor.user, &fill).await?.found(actor.say(
        "that template is gone, or the page can't go there",
        "no such template page on this board (or it's in the trash), or space_id / parent_id can't take a page",
    ))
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

/// Takes the page out of the trash, with the pages that went in with it.
pub async fn restore(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Delete)).await?;
    db::pages::restore(&actor.state.db, board, page)
        .await?
        .found(actor.say("no such page in the trash", "no such page in the board's trash"))
}

/// Deletes a page in the trash for good, with every page under it.
pub async fn delete(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Delete)).await?;
    db::pages::delete(&actor.state.db, board, page)
        .await?
        .found(actor.say("no such page in the trash", "no such page in the board's trash"))
}

/// Puts the page's title and body back to what `revision` said, as a new
/// edit in the caller's name, so nothing after it is lost.
pub async fn restore_revision(actor: &Actor<'_>, board: Uuid, page: Uuid, revision: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    db::pages::restore_revision(&actor.state.db, board, page, revision, actor.user).await?.found(actor.say(
        "no such revision, or the page is in the trash",
        "no such revision of that page, or the page is in the trash",
    ))
}
