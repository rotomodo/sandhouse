//! A board's pages beyond what any document does (`actions::sync`,
//! `actions::space_docs`): MCP makes them from templates here (the app
//! fills a template in itself), and a page's copy takes the pages under
//! it along. Pages are space documents (`db::pages`). Who may see a page
//! is who may see its space.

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
