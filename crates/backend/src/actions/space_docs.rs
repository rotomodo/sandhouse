//! Space documents (`db::space_docs`), however they change but an app's
//! sync (`actions::sync`): a whole file written (MCP's file tools,
//! imports), a new one made, an old version put back, one moved. Reading
//! (and its history) takes what reading its space does; anything else,
//! `Permission::Edit`, and `Delete` to take things out (cards out of a
//! deck) or for the trash, unless only the actor has worked on it
//! (`Actor::may_bin`).
//!
//! A record's document (`Kind::record`: a work item's body) is made,
//! trashed, put back, deleted and moved only with its row, by its own
//! actions (`actions::work_items`), and written whole only by them too:
//! these refuse to (`not_record`). Reading it, its history, and an app's
//! live edits to it (`actions::sync::push`) are as for any document.

use serde_json::Value;
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{
    self,
    space_docs::{Place, Read, Saved, Version, WriteOpts},
    spaces::Holder,
};
use models::{
    board::Permission,
    folder::FOLDER,
    page::PAGE,
    space_doc::{self, Kind},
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
/// what deleting them in the app needs (`Actor::may_bin`).
async fn may_remove(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> bool {
    actor.may_bin(board, doc).await.is_ok()
}

/// Document `doc` as JSON, with the version to write it back from.
pub async fn read(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Read> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    db::space_docs::read(&actor.state.db, board, doc).await?.found(actor.say("no such document", "no such file"))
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
    let opts = WriteOpts { base, may_remove, apart: false };
    let saved = db::space_docs::write(&actor.state.db, board, doc, value, actor.user, opts).await?;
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
    let opts = WriteOpts { base: None, may_remove, apart: true };
    let saved = db::space_docs::write(&actor.state.db, board, doc, value, actor.user, opts).await?;
    Ok(self::saved(actor, saved)?.1)
}

/// Moves document `doc`, with what's under it, within its space or into
/// `space` (another that holds their kinds: a page into another pages
/// space or a wiki): under `parent` there (a folder, or another of its kind
/// for kinds that nest: a page under a page; `None` for the top), just
/// before `before` there, or last. Into another space takes editing in
/// both, as taking it out of one and making it in the other would.
pub async fn place(
    actor: &Actor<'_>,
    board: Uuid,
    doc: Uuid,
    space: Option<Uuid>,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> ActionResult<()> {
    let kind = check_place(actor, board, doc, space).await?;
    if db::space_docs::place(&actor.state.db, board, doc, kind, space, parent, before).await? {
        return Ok(());
    }
    Err(invalid(cant_go_there(actor)))
}

/// Document `doc`'s kind, if the actor may move it, into `space` if given
/// (`place`, and a move an app pushes, `actions::sync`).
pub(crate) async fn check_place(
    actor: &Actor<'_>,
    board: Uuid,
    doc: Uuid,
    space: Option<Uuid>,
) -> ActionResult<&'static dyn Kind> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Write(Permission::Edit)).await?;
    if let Some(space) = space {
        actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    }
    let kind = db::space_docs::kind_of(&actor.state.db, board, doc)
        .await?
        .found(actor.say("no such document", "no such file"))?;
    not_record(actor, kind)?;
    if let Some(parent) = kind.parent() {
        return Err(invalid(format!("a {} stays in its {parent}", kind.name())));
    }
    Ok(kind)
}

/// Why a move `db::space_docs::place` turned down didn't happen.
pub(crate) fn cant_go_there(actor: &Actor<'_>) -> String {
    actor
        .say(
            "it can't go there: it or where it was going is gone or in the trash, that's inside it, or that \
             space doesn't hold it",
            "it can't go there: the file, space_id or parent_id is gone or in the trash, space_id doesn't hold \
             the file's kind (or that of one in it), parent_id isn't a folder (or, for a page, a page) in that \
             space, or parent_id is the file itself or one under it",
        )
        .into_owned()
}

/// Makes a new document of `kind` in `space`, holding `value`, and returns
/// its id. One that belongs to another (a quiz, to its deck: `Kind::parent`)
/// is made in `parent`, which must be in `space`; anything else may be made
/// in a folder there (or, for kinds that nest, under one of its kind:
/// `space_doc::goes_under`).
pub async fn create(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    kind: &dyn Kind,
    mut value: Value,
) -> ActionResult<Uuid> {
    let place = check_new(actor, board, space, parent, kind).await?;
    space_doc::fill_ids(kind.shape(), &mut value);
    let value = kind.parse(value)?;
    space_doc::check_value(kind.shape(), &value)?;
    let id = Uuid::new_v4();
    let mut tx = actor.state.db.begin().await?;
    db::space_docs::create(&mut tx, place, id, kind, &value, actor.user).await?;
    tx.commit().await?;
    Ok(id)
}

/// Whether the actor may make a document of `kind` in `space`, under
/// `parent`: where it goes, if so (`create`, and an app's push of one made
/// on the device).
pub(crate) async fn check_new(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    kind: &dyn Kind,
) -> ActionResult<Place> {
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
        (None, Some(parent)) => {
            let read = db::space_docs::read(db, board, parent).await?;
            let Some(read) = read.filter(|read| read.live && read.space == space) else {
                return Err(ActionError::NotFound("no such folder in that space, or it's in the trash".into()));
            };
            if !space_doc::goes_under(kind, read.kind) {
                return Err(invalid(format!("a {} doesn't go in a {}", kind.name(), read.kind.name())));
            }
        }
    }
    Ok(Place { board, space, parent })
}

/// Moves document `doc`, and what belongs to it, to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    let kind = check_bin(actor, board, doc).await?;
    db::space_docs::trash(&actor.state.db, board, doc, kind, actor.user)
        .await?
        .found(actor.say("that's in the trash already", "that file is in the trash already"))?;
    trashed(actor, doc);
    Ok(())
}

/// What follows document `doc` going in the trash: nobody presents a
/// presentation there.
pub(crate) fn trashed(actor: &Actor<'_>, doc: Uuid) {
    actor.state.presenting.end(doc);
}

/// Takes document `doc` out of the trash.
pub async fn restore(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    let kind = check_bin(actor, board, doc).await?;
    db::space_docs::restore(&actor.state.db, board, doc, kind)
        .await?
        .found(actor.say("that isn't in the trash", "that file isn't in the trash"))
}

/// Document `doc`'s kind, if the actor may put it in the trash, take it
/// out or delete it (`trash`, `restore`, `delete`, and an app's push).
pub(crate) async fn check_bin(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<&'static dyn Kind> {
    actor.may_bin(board, doc).await?;
    let kind = db::space_docs::kind_of(&actor.state.db, board, doc)
        .await?
        .found(actor.say("no such document", "no such file"))?;
    not_record(actor, kind)?;
    Ok(kind)
}

/// Deletes document `doc`, in the trash, for good, with what's under it.
pub async fn delete(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    let kind = check_bin(actor, board, doc).await?;
    db::space_docs::delete(&actor.state.db, board, doc, kind)
        .await?
        .found(actor.say("that isn't in the trash", "that file isn't in the trash"))
}

/// Copies document `doc` (which the actor may read) into its space, as
/// "Copy of …", by the actor (who may add there), and returns the copy's
/// id. What it belongs to (a quiz's deck), it belongs to as well. Copied
/// `into` another parent (a quiz into another deck, anything into a
/// folder), it goes there, in that one's space, keeping its title.
pub async fn duplicate(actor: &Actor<'_>, board: Uuid, doc: Uuid, into: Option<Uuid>) -> ActionResult<Uuid> {
    actor.within(board, Holder::SpaceDoc(doc), Need::Read).await?;
    let db = &actor.state.db;
    let read = db::space_docs::read(db, board, doc).await?;
    let read = read
        .filter(|read| read.live)
        .found(actor.say("no such document, or it's in the trash", "no such file, or it's in the trash"))?;
    not_record(actor, read.kind)?;
    if read.kind.name() == FOLDER.name() {
        return Err(invalid("a folder can't be copied".into()));
    }
    // A page's copy takes the pages under it along, right after it.
    if read.kind.name() == PAGE.name() {
        if into.is_some() {
            return Err(invalid("a page's copy goes beside it".into()));
        }
        return super::pages::duplicate(actor, board, doc).await;
    }
    let mut value = read.value;
    let (space, parent) = match into {
        Some(into) => {
            let target = db::space_docs::read(db, board, into).await?;
            let target = target.filter(|target| target.live).found(
                actor.say("where it was going is gone or in the trash", "no such parent, or it's in the trash"),
            )?;
            (target.space, Some(into))
        }
        None => {
            let most = match read.kind.shape().fields.iter().find(|(key, _)| *key == "title") {
                Some((_, space_doc::Field::Text { max })) => *max,
                _ => usize::MAX,
            };
            let title = format!("Copy of {}", read.kind.title(&value)).chars().take(most).collect::<String>();
            value["title"] = Value::String(title);
            (read.space, read.parent)
        }
    };
    let copy = create(actor, board, space, parent, read.kind, value).await?;
    // A LaTeX document's uploads aren't in it: copied beside it.
    if read.kind.name() == models::latex::LATEX.name() {
        super::latex::copy_uploads(actor, board, doc, copy).await?;
    }
    Ok(copy)
}
