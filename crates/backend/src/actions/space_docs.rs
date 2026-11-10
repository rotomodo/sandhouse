//! Space documents (`db::space_docs`), however they change: an app's raw
//! edits (`api::space_docs`), a whole file written (MCP's file tools,
//! imports), a new one made. Reading takes what reading its space does;
//! anything else, `Permission::Edit`.

use serde_json::Value;
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{
    self,
    space_docs::{Read, Saved},
    spaces::Holder,
};
use models::{
    board::Permission,
    space_doc::{self, DocState, Kind},
};

fn gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(
        actor.say("this has been moved to the trash or deleted", "no such file, or it's in the trash"),
    )
}

/// What a write came to: the document's new `version`, to write from next.
fn saved(actor: &Actor<'_>, saved: Saved) -> ActionResult<(i64, String)> {
    match saved {
        Saved::Kept { head, version } => Ok((head, version)),
        Saved::Gone => Err(gone(actor)),
        Saved::Refused(why) => Err(invalid(why)),
    }
}

/// Document `doc` as JSON, with the version to write it back from.
pub async fn read(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Read> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    db::space_docs::read(&actor.state.db, board, doc).await?.found(actor.say("no such document", "no such file"))
}

/// What an app with edits up to `since` is missing (`db::space_docs::state`).
pub async fn state(actor: &Actor<'_>, board: Uuid, doc: Uuid, since: Option<i64>) -> ActionResult<DocState> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    db::space_docs::state(&actor.state.db, board, doc, since)
        .await?
        .found(actor.say("no such document", "no such file"))
}

/// Takes an app's raw edit in; returns the edit the document is at.
pub async fn push(actor: &Actor<'_>, board: Uuid, doc: Uuid, edit: &[u8]) -> ActionResult<i64> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    let saved = db::space_docs::push(&actor.state.db, board, doc, edit, actor.user).await?;
    Ok(self::saved(actor, saved)?.0)
}

/// Makes `doc` hold `value`, written whole from `base` (the version read);
/// returns the new version.
pub async fn write(
    actor: &Actor<'_>,
    board: Uuid,
    doc: Uuid,
    base: Option<&str>,
    value: Value,
) -> ActionResult<String> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    let saved = db::space_docs::write(&actor.state.db, board, doc, base, value, actor.user).await?;
    Ok(self::saved(actor, saved)?.1)
}

/// Makes a new document of `kind` in `space`, holding `value`, and returns
/// its id.
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    kind: &dyn Kind,
    mut value: Value,
) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let (found, trashed) =
        db::spaces::find(db, board, space).await?.found(actor.say("no such space", "no such space"))?;
    if trashed.is_some() {
        return Err(ActionError::NotFound(actor.say("that space is in the trash", "that space is in the trash")));
    }
    if !kind.spaces().contains(&found.kind) {
        return Err(invalid(format!("a {} can't go in this kind of space", kind.name())));
    }
    space_doc::fill_ids(kind.shape(), &mut value);
    let value = kind.parse(value).map_err(|err| invalid(err.0))?;
    space_doc::check_value(kind.shape(), &value).map_err(|err| invalid(err.0))?;
    let id = Uuid::new_v4();
    let mut tx = db.begin().await?;
    db::space_docs::create(&mut tx, board, space, id, kind, &value, actor.user).await?;
    tx.commit().await?;
    Ok(id)
}
