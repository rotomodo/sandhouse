//! A board's project spaces (`api::spaces`, MCP's `create_space`).

use uuid::Uuid;

use super::{Actor, ActionResult, Need, invalid};
use crate::{
    models::{
        board::Permission,
        space::{Space, SpaceKind, clean_emoji},
    },
    server::db,
};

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
    use crate::server::actions::ActionError;

    #[test]
    fn titles_are_trimmed_and_blank_emoji_is_none() {
        assert_eq!(checked("  Notes ", Some("  ".into())).unwrap(), ("Notes".to_owned(), None));
        assert_eq!(checked("Notes", None).unwrap().1, None);
        assert!(matches!(checked("   ", None), Err(ActionError::BadRequest(_))));
    }
}
