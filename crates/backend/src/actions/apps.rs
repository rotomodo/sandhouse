//! App spaces' apps and what they keep (`api::apps`, MCP's `set_app`,
//! `set_app_data` and `delete_app_data`).

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, spaces::Holder};
use models::{
    app::{MAX_KEYS, MAX_TOTAL, SetOutcome, validate_key, validate_source, validate_value},
    board::Permission,
};

/// Saves the app's HTML (empty or blank takes it back to unwritten), and
/// returns its new version. Writing the app is a space setting
/// (`Permission::Spaces`), since it's code that runs for everyone who
/// opens it.
pub async fn set(actor: &Actor<'_>, board: Uuid, space: Uuid, source: &str) -> ActionResult<i32> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Spaces)).await?;
    validate_source(source).map_err(invalid)?;
    let source = if source.trim().is_empty() { "" } else { source };
    let version = db::apps::save(&actor.state.db, board, space, actor.user, source)
        .await?
        .found("no such app space, or it's in the trash".into())?;
    tracing::info!(board = %board, space = %space, version, "saved an app");
    Ok(version)
}

/// Keeps `value` (JSON text) under `key` in what the app keeps, in place
/// of what was there. Changing what an app keeps is editing
/// (`Permission::Edit`), as through the app itself.
pub async fn set_data(actor: &Actor<'_>, board: Uuid, space: Uuid, key: &str, value: &str) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    validate_key(key).map_err(invalid)?;
    validate_value(value).map_err(invalid)?;
    let value: serde_json::Value =
        serde_json::from_str(value).map_err(|_| ActionError::BadRequest("that value isn't JSON".into()))?;
    match db::apps::set(&actor.state.db, board, space, actor.user, key, &value).await? {
        SetOutcome::Saved => Ok(()),
        SetOutcome::NoSpace => Err(ActionError::NotFound("no such app space, or it's in the trash".into())),
        SetOutcome::Full => Err(ActionError::BadRequest(format!(
            "this app is full: it can keep {MAX_KEYS} values and {} MB in all",
            MAX_TOTAL / (1024 * 1024)
        ))),
    }
}

/// Forgets what the app keeps under `key`, if anything.
pub async fn delete_data(actor: &Actor<'_>, board: Uuid, space: Uuid, key: &str) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    validate_key(key).map_err(invalid)?;
    db::apps::delete(&actor.state.db, board, space, key).await?.found("no such app space, or it's in the trash".into())
}
