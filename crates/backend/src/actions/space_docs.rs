//! Space documents (`db::space_docs`), however they change: an app's raw
//! edits (`api::space_docs`), a whole file written (MCP's file tools,
//! imports), a new one made, an old version put back, one moved. Reading
//! (and its history) takes what reading its space does; anything else,
//! `Permission::Edit`, and `Delete` to take things out (cards out of a
//! deck) or for the trash.
//!
//! A record's document (`Kind::record`: a work item's body) is made,
//! trashed, put back, deleted and moved only with its row, by its own
//! actions (`actions::work_items`), and written whole only by them too:
//! these refuse to (`not_record`). Reading it, its history, and an app's
//! live edits to it (`push`) are as for any document.

use serde_json::Value;
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{
    self,
    space_docs::{Place, Read, Saved, Version},
    spaces::Holder,
};
use models::{
    board::Permission,
    page::PAGE,
    space_doc::{self, DocState, Kind},
};

fn gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(
        actor.say("this has been moved to the trash or deleted", "no such file, or it's in the trash"),
    )
}

/// Refuses what only a record's own actions do to its document
/// (`Kind::record`).
fn not_record(actor: &Actor<'_>, kind: &dyn Kind) -> ActionResult<()> {
    if !kind.record() {
        return Ok(());
    }
    let what = kind.name().replace('-', " ");
    Err(invalid(
        actor
            .say(
                format!("this is a {what}'s; change it from the {what}"),
                format!("that's a {what}'s body, not a file of its own: change it with the {what} tools"),
            )
            .into_owned(),
    ))
}

/// Document `doc`'s kind, which the actor may write; refused if it's a
/// record's (`not_record`).
async fn writable_kind(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<&'static dyn Kind> {
    let kind = db::space_docs::kind_of(&actor.state.db, board, doc)
        .await?
        .found(actor.say("no such document", "no such file"))?;
    not_record(actor, kind)?;
    Ok(kind)
}

/// What a write came to: the document's new `version`, to write from next.
fn saved(actor: &Actor<'_>, saved: Saved) -> ActionResult<(i64, String)> {
    match saved {
        Saved::Kept { head, version, .. } => Ok((head, version)),
        Saved::Gone => Err(gone(actor)),
        Saved::Refused(why) => Err(invalid(why)),
        Saved::Removes => Err(ActionError::Forbidden(Permission::Delete.refusal().into())),
    }
}

/// Whether the actor may take things out of `doc` (cards out of a deck):
/// what deleting them in the app needs.
async fn may_remove(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> bool {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Delete)).await.is_ok()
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
    let may_remove = may_remove(actor, board, doc).await;
    let saved = db::space_docs::push_as(&actor.state.db, board, doc, edit, actor.user, may_remove).await?;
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
    writable_kind(actor, board, doc).await?;
    super::latex::check_texts_clear(actor, doc, &value).await?;
    let may_remove = may_remove(actor, board, doc).await;
    let saved = db::space_docs::write_as(&actor.state.db, board, doc, base, value, actor.user, may_remove).await?;
    Ok(self::saved(actor, saved)?.1)
}

/// Document `doc`'s history, newest first (`db::space_docs::versions`).
pub async fn versions(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Vec<Version>> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    db::space_docs::versions(&actor.state.db, board, doc).await?.found(actor.say("no such document", "no such file"))
}

/// Document `doc` as it read at `version` of its history, with how it read
/// at the version before (`None` for the first).
pub async fn at_version(
    actor: &Actor<'_>,
    board: Uuid,
    doc: Uuid,
    version: Uuid,
) -> ActionResult<(Version, Value, Option<Value>)> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    db::space_docs::at_version(&actor.state.db, board, doc, version)
        .await?
        .found(actor.say("no such version", "no such version of that file (see file_history)"))
}

/// Puts document `doc` back to how it read at `version`, as a new edit by
/// the actor and a version of its own, so the history after it is kept
/// (and this can be undone the same way). Like any write, it takes
/// `Delete` if it would take things out that are in it now.
pub async fn restore_version(actor: &Actor<'_>, board: Uuid, doc: Uuid, version: Uuid) -> ActionResult<String> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    writable_kind(actor, board, doc).await?;
    let (_, value, _) = at_version(actor, board, doc, version).await?;
    super::latex::check_texts_clear(actor, doc, &value).await?;
    let may_remove = may_remove(actor, board, doc).await;
    let saved = db::space_docs::write_apart(&actor.state.db, board, doc, value, actor.user, may_remove).await?;
    Ok(self::saved(actor, saved)?.1)
}

/// Moves document `doc` within its space, with what's under it: under
/// `parent` (another of its kind, for kinds that nest: a page under a
/// page; `None` for the top), just before `before` there, or last.
pub async fn place(
    actor: &Actor<'_>,
    board: Uuid,
    doc: Uuid,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> ActionResult<()> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let read = db::space_docs::read(db, board, doc).await?.found(actor.say("no such document", "no such file"))?;
    not_record(actor, read.kind)?;
    if read.kind.parent().is_some() {
        return Err(invalid(format!("a {} stays in its {}", read.kind.name(), read.kind.parent().unwrap_or_default())));
    }
    if parent.is_some() && !read.kind.nests() {
        return Err(invalid(format!("a {} doesn't go in anything", read.kind.name())));
    }
    if db::space_docs::place(db, board, doc, read.kind, parent, before).await? {
        return Ok(());
    }
    Err(invalid(
        actor
            .say(
                "it can't go there: it or where it was going is gone or in the trash, or that's inside it",
                "it can't go there: the file or parent_id is gone or in the trash, parent_id isn't one of its kind in \
                 the same space, or parent_id is the file itself or one under it",
            )
            .into_owned(),
    ))
}

/// Makes a new document of `kind` in `space`, holding `value`, and returns
/// its id. One that belongs to another (a quiz, to its deck: `Kind::parent`)
/// is made in `parent`, which must be in `space`.
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    kind: &dyn Kind,
    mut value: Value,
) -> ActionResult<Uuid> {
    actor.require_verified()?;
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    not_record(actor, kind)?;
    let db = &actor.state.db;
    let (found, trashed) =
        db::spaces::find(db, board, space).await?.found(actor.say("no such space", "no such space"))?;
    if trashed.is_some() {
        return Err(ActionError::NotFound(actor.say("that space is in the trash", "that space is in the trash")));
    }
    if !kind.spaces().contains(&found.kind) {
        return Err(invalid(format!("a {} can't go in this kind of space", kind.name())));
    }
    match (kind.parent(), parent) {
        (None, None) => {}
        (Some(needed), Some(parent)) => {
            let read = db::space_docs::read(db, board, parent).await?;
            let fits = read.is_some_and(|read| read.live && read.kind.name() == needed && read.space == space);
            if !fits {
                return Err(ActionError::NotFound(
                    format!("no such {needed} in that space, or it's in the trash").into(),
                ));
            }
        }
        (Some(needed), None) => return Err(invalid(format!("a {} goes in a {needed}: say which", kind.name()))),
        (None, Some(parent)) if kind.nests() => {
            let read = db::space_docs::read(db, board, parent).await?;
            let fits = read.is_some_and(|read| read.live && read.kind.name() == kind.name() && read.space == space);
            if !fits {
                return Err(ActionError::NotFound(
                    format!("no such {} in that space, or it's in the trash", kind.name()).into(),
                ));
            }
        }
        (None, Some(_)) => return Err(invalid(format!("a {} doesn't go in anything", kind.name()))),
    }
    space_doc::fill_ids(kind.shape(), &mut value);
    let value = kind.parse(value).map_err(|err| invalid(err.0))?;
    space_doc::check_value(kind.shape(), &value).map_err(|err| invalid(err.0))?;
    let id = Uuid::new_v4();
    let mut tx = db.begin().await?;
    db::space_docs::create(&mut tx, Place { board, space, parent }, id, kind, &value, actor.user).await?;
    tx.commit().await?;
    Ok(id)
}

/// Moves document `doc`, and what belongs to it, to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Delete)).await?;
    let db = &actor.state.db;
    let read = db::space_docs::read(db, board, doc).await?.found(actor.say("no such document", "no such file"))?;
    not_record(actor, read.kind)?;
    db::space_docs::trash(db, board, doc, read.kind, actor.user)
        .await?
        .found(actor.say("that's in the trash already", "that file is in the trash already"))?;
    // Nobody presents a presentation in the trash.
    actor.state.presenting.end(doc);
    Ok(())
}

/// Takes document `doc` out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Delete)).await?;
    let db = &actor.state.db;
    let read = db::space_docs::read(db, board, doc).await?.found(actor.say("no such document", "no such file"))?;
    not_record(actor, read.kind)?;
    db::space_docs::restore(db, board, doc, read.kind)
        .await?
        .found(actor.say("that isn't in the trash", "that file isn't in the trash"))
}

/// Copies document `doc` (which the actor may read) into its space, as
/// "Copy of …", by the actor (who may add there), and returns the copy's
/// id. What it belongs to (a quiz's deck), it belongs to as well.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Uuid> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    let db = &actor.state.db;
    let read = db::space_docs::read(db, board, doc).await?;
    let read = read
        .filter(|read| read.live)
        .found(actor.say("no such document, or it's in the trash", "no such file, or it's in the trash"))?;
    not_record(actor, read.kind)?;
    // A page's copy takes the pages under it along, right after it.
    if read.kind.name() == PAGE.name() {
        return super::pages::duplicate(actor, board, doc).await;
    }
    let mut value = read.value;
    let most = match read.kind.shape().fields.iter().find(|(key, _)| *key == "title") {
        Some((_, space_doc::Field::Text { max })) => *max,
        _ => usize::MAX,
    };
    let title = format!("Copy of {}", read.kind.title(&value)).chars().take(most).collect::<String>();
    value["title"] = Value::String(title);
    let copy = create(actor, board, read.space, read.parent, read.kind, value).await?;
    // A LaTeX document's uploads aren't in it: copied beside it.
    if read.kind.name() == models::latex::LATEX.name() {
        super::latex::copy_uploads(actor, board, doc, copy).await?;
    }
    Ok(copy)
}

/// Gives document `doc`, of `kind`, a new title (already checked), its
/// content left be.
pub async fn retitle(actor: &Actor<'_>, board: Uuid, doc: Uuid, kind: &dyn Kind, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    not_record(actor, kind)?;
    let changed = db::space_docs::change(&actor.state.db, board, doc, kind, actor.user, |value| {
        value["title"] = Value::String(title.to_owned());
        Ok(())
    })
    .await?;
    match changed {
        db::space_docs::Changed::Done(()) => Ok(()),
        db::space_docs::Changed::Gone => Err(gone(actor)),
        db::space_docs::Changed::Refused(why) => Err(invalid(why)),
    }
}
