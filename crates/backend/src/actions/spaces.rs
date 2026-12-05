//! A board's project spaces (`api::spaces`, MCP's `create_space`,
//! `update_space`, `move_space`, `set_space_visibility`, `trash_space` and
//! `restore_space`). Changing one takes `Permission::Spaces`, the trash
//! `Delete`; in your own private space, your role doesn't limit you. Who
//! sees one is `set_visibility`'s, with rules of its own.

use uuid::Uuid;

use super::{ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    board::{Access, Permission},
    space::{Space, SpaceKind, Visibility, clean_emoji},
};

/// Adds a space after the others. With no title (or a blank one), it's
/// named after its kind (`SpaceKind::default_title`). Any member can add a
/// `private` one, just for them, whatever their role. A wiki starts with
/// its home page (`home_page`), to be written.
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    kind: SpaceKind,
    title: &str,
    emoji: Option<String>,
    private: bool,
) -> ActionResult<Space> {
    let to = if private { Visibility::Private } else { Visibility::Board };
    create_as(actor, board, kind, title, emoji, to).await
}

/// `create`, seen by `to` from the start. It's made private, or for chosen
/// members private and then theirs, so any member may add one of those;
/// shared with the board (or public), as `set_visibility` would allow.
pub async fn create_as(
    actor: &Actor<'_>,
    board: Uuid,
    kind: SpaceKind,
    title: &str,
    emoji: Option<String>,
    to: Visibility,
) -> ActionResult<Space> {
    actor.require_verified()?;
    if !kind.offered() {
        return Err(invalid(format!("{} spaces aren't available", kind.label())));
    }
    let private = !matches!(to, Visibility::Board | Visibility::Public);
    let access = actor.reach(board).await?;
    actor.allow(access.clone(), Need::Write(Permission::Spaces), private)?;
    let db = &actor.state.db;
    let title = match title.trim() {
        "" => kind.default_title(&db::spaces::list(db, board, actor.user).await?),
        typed => typed.to_owned(),
    };
    let (title, emoji) = checked(&title, emoji)?;
    // One transaction: a wiki comes with its home page, and who sees it is
    // set, or nothing's made at all.
    let mut tx = db.begin().await?;
    let mut space = db::spaces::create(&mut *tx, board, kind, &title, emoji.as_deref(), actor.user, private).await?;
    if kind == SpaceKind::Wiki
        && let Some(page) =
            db::pages::create(&mut *tx, board, space.id, None, actor.user, HOME_TITLE, &home_body(&title)).await?
        && db::spaces::set_home(&mut *tx, board, space.id, Some(page)).await?
    {
        space.home_page = Some(page);
    }
    let (to, changed) = visibility_change(actor, access, &space, to)?;
    if changed {
        let gone = || actor.say("no such space", "that space is gone");
        db::spaces::set_visibility(&mut *tx, board, space.id, &to, actor.user).await?.found(gone())?;
        space = db::spaces::find(&mut *tx, board, space.id).await?.found(gone())?.0;
    }
    tx.commit().await?;
    Ok(space)
}

/// A new wiki's home page.
const HOME_TITLE: &str = "Home";

/// What a new wiki's home page starts with: where to say what it's for,
/// and to link to its other pages.
fn home_body(wiki: &str) -> String {
    format!(
        "Welcome to {wiki}. Say here what it's for and who it's for.\n\n\
         ## Where to start\n\n\
         Link to the main pages by their titles, like `[[Page title]]`.\n"
    )
}

/// Makes `page` the wiki's home page, where it opens, or (`None`) leaves
/// it to open on its first page. Takes `Permission::Spaces`, like its
/// other settings.
pub async fn set_home(actor: &Actor<'_>, board: Uuid, space: Uuid, page: Option<Uuid>) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Spaces)).await?;
    db::spaces::set_home(&actor.state.db, board, space, page).await?.found(actor.say(
        "no such wiki, or that page isn't in it",
        "that isn't a wiki out of the trash, or page_id isn't one of its pages",
    ))
}

/// A new title, and an emoji or (`None`) the kind's icon.
pub async fn update(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    title: &str,
    emoji: Option<String>,
) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Spaces)).await?;
    let (title, emoji) = checked(title, emoji)?;
    db::spaces::update(&actor.state.db, board, space, &title, emoji.as_deref())
        .await?
        .found(actor.say("no such space, or it's in the trash", "that space is gone or in the trash"))
}

/// Changes who sees a space (`Visibility`), from wherever it is now:
/// - private: only whoever added it may, as it hides it from everyone else;
/// - chosen members: whoever added it, or anyone with `Permission::Spaces`.
///   Whoever chooses is always on the list, and only the board's members
///   go on it (others are left off);
/// - the whole board: `Spaces`, as for adding a shared space;
/// - public: `Publish`, for a kind that can be (`SpaceKind::can_be_public`),
///   and `Spaces` too from private or chosen members.
///
/// Leaving public (for any other) takes `Publish` as well. The same level
/// again is nothing to do, except a new list of members.
pub async fn set_visibility(actor: &Actor<'_>, board: Uuid, space: Uuid, to: Visibility) -> ActionResult<Visibility> {
    let access = actor.within(board, Holder::Space(space), Need::Read).await?;
    let db = &actor.state.db;
    let gone = || actor.say("no such space, or it's in the trash", "that space is gone or in the trash");
    let Some((found, None)) = db::spaces::find(db, board, space).await? else {
        return Err(super::ActionError::NotFound(gone()));
    };
    let (to, changed) = visibility_change(actor, access, &found, to)?;
    if !changed {
        return Ok(to);
    }
    db::spaces::set_visibility(db, board, space, &to, actor.user).await?.found(gone())?;
    tracing::info!(board = %board, space = %space, visibility = to.label(), "changed who can see a space");
    Ok(to)
}

/// The space dialog's Save: a new title and emoji (`update`) and who sees
/// it (`set_visibility`), in one transaction, each checked as on its own,
/// the change of title against how the space is now. Made private, though,
/// it's the caller's own (only whoever added it may), so theirs to rename
/// whatever their role.
pub async fn save(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    title: &str,
    emoji: Option<String>,
    to: Visibility,
) -> ActionResult<Visibility> {
    let access = actor.within(board, Holder::Space(space), Need::Read).await?;
    let db = &actor.state.db;
    let gone = || actor.say("no such space, or it's in the trash", "that space is gone or in the trash");
    let Some((found, None)) = db::spaces::find(db, board, space).await? else {
        return Err(super::ActionError::NotFound(gone()));
    };
    let (to, changed) = visibility_change(actor, access, &found, to)?;
    let (title, emoji) = checked(title, emoji)?;
    let renamed = title != found.title || emoji != found.emoji;
    if renamed && !(changed && to == Visibility::Private) {
        actor.within(board, Holder::Space(space), Need::Write(Permission::Spaces)).await?;
    }
    if !renamed && !changed {
        return Ok(to);
    }
    let mut tx = db.begin().await?;
    if renamed {
        db::spaces::update(&mut *tx, board, space, &title, emoji.as_deref()).await?.found(gone())?;
    }
    if changed {
        db::spaces::set_visibility(&mut *tx, board, space, &to, actor.user).await?.found(gone())?;
    }
    tx.commit().await?;
    if changed {
        tracing::info!(board = %board, space = %space, visibility = to.label(), "changed who can see a space");
    }
    Ok(to)
}

/// What `found` would be seen by (`to`, chosen members made a list with
/// the caller on it, each once) and whether that's a change, if the caller
/// (with `access` on its board) may make it: `set_visibility`'s rules.
fn visibility_change(
    actor: &Actor<'_>,
    access: Access,
    found: &Space,
    to: Visibility,
) -> ActionResult<(Visibility, bool)> {
    let was = found.visibility();
    let to = match to {
        Visibility::Members(mut members) => {
            if members.len() > Visibility::MAX_MEMBERS {
                return Err(invalid(format!("a space can have at most {} chosen members", Visibility::MAX_MEMBERS)));
            }
            members.push(actor.user);
            members.sort_unstable();
            members.dedup();
            Visibility::Members(members)
        }
        to => to,
    };
    if was == to {
        return Ok((to, false));
    }
    let creator = found.created_by == Some(actor.user);
    let mut needs = Vec::new();
    if was == Visibility::Public {
        needs.push(Permission::Publish);
    }
    match &to {
        Visibility::Private if !creator => {
            return Err(super::ActionError::Forbidden("only whoever added a space can make it private".into()));
        }
        Visibility::Private => {}
        Visibility::Members(_) if !creator => needs.push(Permission::Spaces),
        Visibility::Members(_) => {}
        Visibility::Board => needs.push(Permission::Spaces),
        Visibility::Public => {
            if !found.kind.can_be_public() {
                return Err(invalid(format!("{} spaces can't be public", found.kind.label())));
            }
            needs.push(Permission::Publish);
            if matches!(was, Visibility::Private | Visibility::Members(_)) {
                needs.push(Permission::Spaces);
            }
        }
    }
    // A change through MCP is a change, even with nothing else to check.
    actor.allow(access.clone(), Need::Write(Permission::Spaces), true)?;
    for need in needs {
        actor.allow(access.clone(), Need::Write(need), false)?;
    }
    Ok((to, true))
}

/// Moves a space just before space `before`, or last.
pub async fn place(actor: &Actor<'_>, board: Uuid, space: Uuid, before: Option<Uuid>) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Spaces)).await?;
    db::spaces::place(&actor.state.db, board, space, before).await?.found(actor.say(
        "no such space, or it's in the trash",
        "that space is gone or in the trash, or `before` isn't another space on this board",
    ))
}

/// Moves a space, with everything in it, to the trash, ending any of its
/// presentations being presented live.
pub async fn trash(actor: &Actor<'_>, board: Uuid, space: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Delete)).await?;
    let state = actor.state;
    db::spaces::trash(&state.db, board, space, actor.user).await?.found(
        actor.say("no such space, or it's in the trash already", "no such space, or it's in the trash already"),
    )?;
    for session in state.presenting.live(board) {
        if let Ok(Some(found)) = db::space_docs::read(&state.db, board, session.presentation).await
            && found.space == space
        {
            state.presenting.end(session.presentation);
        }
    }
    Ok(())
}

/// Takes a space, with what went into the trash with it, out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, space: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Delete)).await?;
    db::spaces::restore(&actor.state.db, board, space)
        .await?
        .found(actor.say("no such space in the trash", "no such space in the trash"))
}

/// The title, trimmed and checked, and the emoji, cleaned (`None` when
/// empty).
pub fn checked(title: &str, emoji: Option<String>) -> ActionResult<(String, Option<String>)> {
    let title = title.trim().to_owned();
    Space::validate_title(&title)?;
    let emoji = match emoji.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(emoji) => Some(clean_emoji(emoji)?),
    };
    Ok((title, emoji))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ActionError;

    #[test]
    fn titles_are_trimmed_and_blank_emoji_is_none() {
        assert_eq!(checked("  Notes ", Some("  ".into())).unwrap(), ("Notes".to_owned(), None));
        assert_eq!(checked("Notes", None).unwrap().1, None);
        assert!(matches!(checked("   ", None), Err(ActionError::BadRequest(_))));
    }
}
