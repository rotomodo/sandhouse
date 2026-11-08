//! A board's pages (`api::pages`, and MCP's page tools: `create_page`,
//! `update_page`, `trash_page`, `duplicate_page`, `move_page`,
//! `restore_page`, `restore_revision`), and new pages made from templates.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use chrono::{NaiveDateTime, Utc};
use models::{
    board::Permission,
    page::{Page, PageVisibility, Saved, TemplateFill},
    space::{Visibility, clean_emoji},
    user::PublicUser,
};
use crate::db::{self, spaces::Holder};

/// Adds a page to `space`, under `parent` if given, with `body` (the app
/// adds them empty), and returns its id.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, parent: Option<Uuid>, title: &str, body: &str) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    // Not under a page limited to others (`PageLimit`).
    if let Some(parent) = parent {
        actor.within(board, Holder::Page(parent), Need::Read).await?;
    }
    let title = title.trim();
    Page::validate(title, body).map_err(invalid)?;
    // One transaction: never a page without the body it was made with.
    let mut tx = actor.state.db.begin().await?;
    let id = db::pages::create(&mut *tx, board, space, parent, actor.user, title).await?.found(actor.say(
        "no such space, or page to put it under",
        "parent_id isn't a page in that space, or it's in the trash",
    ))?;
    if !body.is_empty() {
        db::pages::save(&mut *tx, board, id, actor.user, title, body).await?;
    }
    tx.commit().await?;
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

/// Gives the page a new title, leaving its body be.
pub async fn rename(actor: &Actor<'_>, board: Uuid, page: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let title = title.trim();
    Page::validate(title, "").map_err(invalid)?;
    db::pages::rename(&actor.state.db, board, page, actor.user, title)
        .await?
        .found(actor.say("this page has been moved to the trash or deleted", "that page has been moved to the trash or deleted"))
}

/// Gives the page an icon in place of the page icon, or (with `None`, or
/// nothing but spaces) takes it away.
pub async fn set_emoji(actor: &Actor<'_>, board: Uuid, page: Uuid, emoji: Option<&str>) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    let emoji = match emoji.map(str::trim).filter(|emoji| !emoji.is_empty()) {
        Some(emoji) => Some(clean_emoji(emoji).map_err(invalid)?),
        None => None,
    };
    db::pages::set_emoji(&actor.state.db, board, page, emoji.as_deref())
        .await?
        .found(actor.say("this page has been moved to the trash or deleted", "that page has been moved to the trash or deleted"))
}

/// Makes the page a template, or stops it being one.
pub async fn set_template(actor: &Actor<'_>, board: Uuid, page: Uuid, template: bool) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    db::pages::set_template(&actor.state.db, board, page, template)
        .await?
        .found(actor.say("this page has been moved to the trash or deleted", "that page has been moved to the trash or deleted"))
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
    // Not under a page limited to others (`PageLimit`).
    if let Some(parent) = parent {
        actor.within(board, Holder::Page(parent), Need::Read).await?;
    }
    let db = &actor.state.db;
    let me = db::users::find_by_id(db, actor.user).await?.map(PublicUser::from);
    let me = me.as_ref().map_or("someone", PublicUser::display_name);
    let fill = TemplateFill::at(at.unwrap_or_else(|| Utc::now().naive_utc()), me);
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
pub async fn place(actor: &Actor<'_>, board: Uuid, page: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> ActionResult<()> {
    actor.within(board, Holder::Page(page), Need::Write(Permission::Edit)).await?;
    if let Some(parent) = parent {
        actor.within(board, Holder::Page(parent), Need::Read).await?;
    }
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

/// Who sees the page, for its settings: its own limit, and who sees what's
/// above it (`PageVisibility`).
pub async fn visibility(actor: &Actor<'_>, board: Uuid, page: Uuid) -> ActionResult<PageVisibility> {
    actor.within(board, Holder::Page(page), Need::Read).await?;
    db::pages::visibility(&actor.state.db, board, page).await?.found(actor.say("no such page", "no such page on this board"))
}

/// Limits who sees the page (and the pages under it) to fewer than see
/// what's above it, or (`None`) takes its limit away: one of
/// `PageVisibility::choices`. Takes `Edit`, and being whoever added the
/// page or `Spaces`; limiting it to yourself takes having added it, and
/// keeping it off a public wiki (`Board`) or putting it back may be done
/// with `Publish` instead of `Spaces`. Whoever chooses people, and whoever
/// added the page, are always among them.
pub async fn set_visibility(actor: &Actor<'_>, board: Uuid, page: Uuid, to: Option<Visibility>) -> ActionResult<Option<Visibility>> {
    let access = actor.within(board, Holder::Page(page), Need::Read).await?;
    let db = &actor.state.db;
    let gone = || actor.say("no such page, or it's in the trash", "that page is gone or in the trash");
    let found = db::pages::visibility(db, board, page).await?.found(gone())?;
    let to = match to {
        Some(Visibility::Members(mut members)) => {
            if members.len() > Visibility::MAX_MEMBERS {
                return Err(invalid(format!("a page can have at most {} chosen people", Visibility::MAX_MEMBERS)));
            }
            // Whoever chooses, and whoever added the page, are always on it.
            members.push(actor.user);
            members.extend(found.created_by);
            members.sort_unstable();
            members.dedup();
            // Only those who see what it's in.
            if let Visibility::Members(above) = &found.above
                && members.iter().any(|member| !above.contains(member))
            {
                return Err(invalid("only people who can see what the page is in can be chosen".into()));
            }
            Some(Visibility::Members(members))
        }
        to => to,
    };
    if found.own == to {
        return Ok(to);
    }
    if let Some(level) = &to
        && !found.choices().iter().any(|choice| choice.same_level(level))
    {
        return Err(invalid(match found.above {
            Visibility::Private => "only one person sees what this page is in, so it can't be limited any further".into(),
            _ => format!("a page here can't be limited to \"{}\": only to fewer than see what it's in", level.label()),
        }));
    }
    let creator = found.created_by == Some(actor.user);
    // A change through MCP is a change, even with nothing else to check.
    let access = actor.allow(access, Need::Write(Permission::Edit), false)?;
    if to == Some(Visibility::Private) && !creator {
        return Err(ActionError::Forbidden("only the page's creator can make it visible to only them".into()));
    }
    // A page that's yours alone only you see. Otherwise it takes being its
    // creator or managing spaces (or, to keep it off a public wiki or put
    // it back, publishing them).
    let was_yours = found.own == Some(Visibility::Private);
    if !creator && !was_yours {
        let publishing = matches!((&found.own, &to), (Some(Visibility::Board), None) | (None, Some(Visibility::Board)));
        let managing = actor.allow(access.clone(), Need::Write(Permission::Spaces), false).is_ok();
        let publisher = publishing && actor.allow(access, Need::Write(Permission::Publish), false).is_ok();
        if !managing && !publisher {
            return Err(ActionError::Forbidden(
                "only whoever added a page, or someone who can manage spaces, can change who sees it".into(),
            ));
        }
    }
    db::pages::set_limit(db, board, page, to.as_ref(), actor.user).await?.found(gone())?;
    tracing::info!(board = %board, page = %page, limit = to.as_ref().map_or("none", Visibility::slug), "changed who can see a page");
    Ok(to)
}
