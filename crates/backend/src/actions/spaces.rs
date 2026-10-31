//! A board's project spaces (`api::spaces`, MCP's `create_space`,
//! `update_space`, `move_space`, `trash_space` and `restore_space`).
//! Changing one takes `Permission::Spaces`, the trash `Delete`; in your own
//! private space, your role doesn't limit you.

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    space::{Space, SpaceKind, clean_emoji},
};
use crate::db::{self, spaces::Holder};

/// Adds a space after the others. With no title (or a blank one), it's
/// named after its kind (`SpaceKind::default_title`). Any member can add a
/// `private` one, just for them, whatever their role.
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    kind: SpaceKind,
    title: &str,
    emoji: Option<String>,
    private: bool,
) -> ActionResult<Space> {
    actor.require_verified()?;
    let access = actor.reach(board).await?;
    actor.allow(access, Need::Write(Permission::Spaces), private)?;
    let db = &actor.state.db;
    let title = match title.trim() {
        "" => kind.default_title(&db::spaces::list(db, board, actor.user).await?),
        typed => typed.to_owned(),
    };
    let (title, emoji) = checked(&title, emoji)?;
    Ok(db::spaces::create(db, board, kind, &title, emoji.as_deref(), actor.user, private).await?)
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
        if let Ok(Some(found)) = db::presentations::find(&state.db, board, session.presentation).await
            && found.space_id == space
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
    Space::validate_title(&title).map_err(invalid)?;
    let emoji = match emoji.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(emoji) => Some(clean_emoji(emoji).map_err(invalid)?),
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
