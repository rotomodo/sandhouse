//! A board's pages (`api::pages`; MCP writes them as `.smd` files through
//! `actions::space_docs`, and makes them from templates and copies them
//! here), and new pages made from templates.
//! Pages are space documents (`db::pages`); the editor's typing comes in
//! as Loro edits (`api::docs`, `actions::space_docs::push`). Who may see a
//! page is who may see its space.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, pages::Body, space_docs::Changed, spaces::Holder};
use chrono::{NaiveDateTime, Utc};
use models::{board::Permission, page::Page, space::clean_emoji, user::PublicUser};

/// What's said when a page can't be changed.
fn gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(
        actor.say(
            "this page has been moved to the trash or deleted",
            "that page has been moved to the trash or deleted",
        ),
    )
}

/// What a change came to.
fn changed(actor: &Actor<'_>, changed: Changed<()>) -> ActionResult<()> {
    match changed {
        Changed::Done(()) => Ok(()),
        Changed::Gone => Err(gone(actor)),
        Changed::Refused(why) => Err(invalid(why)),
    }
}

/// Adds a page to `space`, under `parent` if given, with `body` (the app
/// adds them empty), and returns its id.
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    title: &str,
    body: &str,
) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    Page::validate(title, body).map_err(invalid)?;
    db::pages::create(&actor.state.db, board, space, parent, actor.user, title, body).await?.found(
        actor.say(
            "no such space, or page to put it under",
            "parent_id isn't a page in that space, or it's in the trash",
        ),
    )
}

/// Saves a new title (if given) and body (`Body`) in the caller's name, as
/// an edit on the page as it is now, so nobody's typing is undone.
pub async fn save(actor: &Actor<'_>, board: Uuid, page: Uuid, title: Option<&str>, body: Body<'_>) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let title = title.map(str::trim);
    let new_body = match body {
        Body::Replace(body) | Body::Append(body) => body,
        Body::Keep => "",
    };
    Page::validate(title.unwrap_or_default(), new_body).map_err(invalid)?;
    let saved = db::pages::edit(&actor.state.db, board, page, actor.user, title, body).await?;
    changed(actor, saved)
}

/// Gives the page a new title, leaving its body be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, page: Uuid, title: &str) -> ActionResult<()> {
    save(actor, board, page, Some(title), Body::Keep).await
}

/// Gives the page an icon in place of the page icon, or (with `None`, or
/// nothing but spaces) takes it away.
pub async fn set_emoji(actor: &Actor<'_>, board: Uuid, page: Uuid, emoji: Option<&str>) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let emoji = match emoji.map(str::trim).filter(|emoji| !emoji.is_empty()) {
        Some(emoji) => Some(clean_emoji(emoji).map_err(invalid)?),
        None => None,
    };
    let set = db::pages::set_emoji(&actor.state.db, board, page, actor.user, emoji.as_deref()).await?;
    changed(actor, set)
}

/// Makes the page a template, or stops it being one.
pub async fn set_template(actor: &Actor<'_>, board: Uuid, page: Uuid, template: bool) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let set = db::pages::set_template(&actor.state.db, board, page, actor.user, template).await?;
    changed(actor, set)
}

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
pub async fn place(
    actor: &Actor<'_>,
    board: Uuid,
    page: Uuid,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    if db::pages::place(&actor.state.db, board, page, parent, before).await? {
        return Ok(());
    }
    Err(ActionError::BadRequest(
        actor
            .say(
                "it can't go there: it or the page it was going in is gone or in the trash, or that page is inside it",
                "it can't go there: the page or parent_id is gone or in the trash, parent_id isn't a page in the same \
                 space, or parent_id is the page itself or one under it",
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
