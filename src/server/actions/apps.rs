//! App spaces' apps (`api::apps`, MCP's `set_app`).

use uuid::Uuid;

use super::{Actor, ActionResult, Found, Need, invalid};
use crate::{
    models::{app::validate_source, board::Permission},
    server::db::{self, spaces::Holder},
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
