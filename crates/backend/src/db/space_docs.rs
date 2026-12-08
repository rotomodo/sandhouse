//! Space documents (`models::space_doc`): decks and quizzes now, the rest
//! of what spaces hold to follow. Each is a Loro document saved as a
//! snapshot up to edit `folded` (`space_docs`) and the edits after it
//! (`space_doc_edits`), folded in now and then (`fold`).
//!
//! The row also keeps what SQL reads (`title`, `plain_text`, `item_ids`,
//! `size`, `summary`, `wiki_links`), taken from the document by its kind
//! with every edit, in the same transaction. Nothing writes them any other
//! way, but a data migration filling in a new one for the rows already
//! there (`migrate`).
//!
//! Every change goes through `open`, which locks the row, so edits, the
//! snapshot and what's kept for SQL move together. Apps send raw Loro
//! edits (`push`), checked by `space_doc::accept`; assistants and imports
//! write whole documents (`write`), made into edits from the version they
//! read; the server's own changes (`change_open`) edit the JSON and keep the
//! difference. See docs/plans/document-store.md.
//!
//! A document in the trash, or whose space or parent (a quiz's deck) is,
//! can be read but not changed. Deleting one deletes what belongs to it.

use chrono::{DateTime, Utc};
use loro::{ExportMode, LoroDoc, VersionVector};
use models::{
    collab::Bytes,
    space_doc::{self, DocState, Kind},
    user::PublicUser,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::{PgConnection, PgExecutor, PgPool, Postgres, Transaction, types::Uuid};

use super::{Affects, decode};

/// How many edits a document's log runs to past its snapshot before `fold`
/// puts them in it.
pub const FOLD_AFTER: i64 = 200;
/// How many documents one `fold` does at most.
const FOLD_BATCH: i64 = 100;
/// Someone's saves are one version while they come less than this many
/// minutes apart.
const VERSION_WINDOW_MINUTES: i32 = 10;
/// How many versions a document's history keeps.
const MAX_VERSIONS: i64 = 200;

fn kind_named(name: &str) -> sqlx::Result<&'static dyn Kind> {
    space_doc::kind(name).ok_or_else(|| decode(format!("no kind of space document called {name}")))
}

/// The board document `id` is on, if there's one.
pub async fn board_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT board_id FROM space_docs WHERE id = $1", id).fetch_optional(db).await
}

/// The kind of document `id` on `board`, if there's one.
pub async fn kind_of(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<&'static dyn Kind>> {
    let kind = sqlx::query_scalar!("SELECT kind FROM space_docs WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await?;
    kind.map(|kind| kind_named(&kind)).transpose()
}

/// Whether `user` made document `id` on `board`, and everything under it
/// (a deck's quizzes, a folder's contents), and nobody else has changed
/// any of them (`others_edited`): what lets someone who may add documents
/// but not delete them put it in the trash. False if there's no such
/// document.
pub async fn only_by(db: &PgPool, board: Uuid, id: Uuid, user: Uuid) -> sqlx::Result<bool> {
    let only = sqlx::query_scalar!(
        r#"WITH RECURSIVE tree AS (
               SELECT id, created_by, others_edited FROM space_docs WHERE board_id = $1 AND id = $2
               UNION ALL
               SELECT d.id, d.created_by, d.others_edited FROM space_docs d JOIN tree t ON d.parent_id = t.id
           )
           SELECT COALESCE(bool_and(created_by IS NOT DISTINCT FROM $3 AND NOT others_edited), false) AS "only!"
           FROM tree"#,
        board,
        id,
        user,
    )
    .fetch_one(db)
    .await?;
    Ok(only)
}

/// A document, open in a transaction that holds its row.
pub struct Open {
    pub id: Uuid,
    pub doc: LoroDoc,
    pub kind: &'static dyn Kind,
    pub space: Uuid,
    pub head: i64,
    folded: i64,
    /// Out of the trash, it, its space and its parent.
    pub live: bool,
    /// What it held when opened: anything past this is new.
    opened_at: VersionVector,
}

impl Open {
    /// What it holds now as `T`, its kind's file type. One that doesn't
    /// read as that (which its kind's rules rule out) is an error.
    pub fn value_as<T: DeserializeOwned>(&self) -> sqlx::Result<T> {
        serde_json::from_value(space_doc::read(&self.doc)).map_err(decode)
    }
}

/// Its snapshot with the edits after `folded` taken in.
async fn load(conn: &mut PgConnection, id: Uuid, snapshot: &[u8], folded: i64) -> sqlx::Result<LoroDoc> {
    let edits =
        sqlx::query_scalar!("SELECT edit FROM space_doc_edits WHERE doc_id = $1 AND seq > $2 ORDER BY seq", id, folded)
            .fetch_all(&mut *conn)
            .await?;
    assemble(snapshot, &edits)
}

/// A snapshot with `edits` (those after it, in order) taken in.
pub(crate) fn assemble(snapshot: &[u8], edits: &[Vec<u8>]) -> sqlx::Result<LoroDoc> {
    let doc = space_doc::load(snapshot).map_err(decode)?;
    if !edits.is_empty() {
        doc.import_batch(edits).map_err(decode)?;
    }
    Ok(doc)
}

/// Opens document `id` on `board` in `tx`, locking its row. `None` if
/// there's no such document there. One query, its edits past the
/// snapshot and all: every push waits on it.
pub async fn open(tx: &mut Transaction<'_, Postgres>, board: Uuid, id: Uuid) -> sqlx::Result<Option<Open>> {
    let Some(row) = sqlx::query!(
        r#"SELECT d.kind, d.space_id, d.snapshot, d.folded, d.head,
                  (d.trashed_at IS NULL AND s.trashed_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM space_docs p WHERE p.id = d.parent_id AND p.trashed_at IS NOT NULL))
                  AS "live!",
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded ORDER BY e.seq)
                  AS "edits!"
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.id = $2
           FOR UPDATE OF d"#,
        board,
        id,
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    // Its edits are numbered from the snapshot to `head` without a gap. A
    // push that waited on the row reads the row as it is now but the edits
    // as they were when it started, so one saved meanwhile is missing:
    // then they're read again.
    let doc = match i64::try_from(row.edits.len()) == Ok(row.head - row.folded) {
        true => assemble(&row.snapshot, &row.edits)?,
        false => load(tx, id, &row.snapshot, row.folded).await?,
    };
    let opened_at = doc.oplog_vv();
    Ok(Some(Open {
        id,
        doc,
        kind: kind_named(&row.kind)?,
        space: row.space_id,
        head: row.head,
        folded: row.folded,
        live: row.live,
        opened_at,
    }))
}

/// `open`, if document `id` is of `kind` and can be changed: it, its space
/// and its parent out of the trash (`Open::live`). `None` otherwise.
pub async fn open_live(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
) -> sqlx::Result<Option<Open>> {
    Ok(open(tx, board, id).await?.filter(|open| open.live && open.kind.name() == kind.name()))
}

/// Where a new document goes.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub board: Uuid,
    pub space: Uuid,
    /// What it belongs to for good, if anything (a quiz's deck).
    pub parent: Option<Uuid>,
}

/// Makes document `id`, of `kind`, at `place`, holding `value` (as
/// `Kind::parse` gave it), by `by`.
pub async fn create(
    tx: &mut Transaction<'_, Postgres>,
    place: Place,
    id: Uuid,
    kind: &dyn Kind,
    value: &Value,
    by: Uuid,
) -> sqlx::Result<()> {
    let doc = space_doc::new_doc();
    space_doc::check_value(kind.shape(), value).map_err(decode)?;
    space_doc::write(&doc, kind.shape(), value).map_err(decode)?;
    create_from(tx, place, id, kind, &doc, by).await
}

/// `create`, from a document already made (on a device, which keeps
/// editing its copy: the server's has to be that one, edits and all).
pub async fn create_from(
    tx: &mut Transaction<'_, Postgres>,
    place: Place,
    id: Uuid,
    kind: &dyn Kind,
    doc: &LoroDoc,
    by: Uuid,
) -> sqlx::Result<()> {
    let snapshot = doc.export(ExportMode::Snapshot).map_err(decode)?;
    let value = space_doc::read(doc);
    // Last among what's beside it, of any kind.
    sqlx::query!(
        "INSERT INTO space_docs (id, board_id, space_id, parent_id, kind, snapshot, title, plain_text, item_ids, size,
                                 summary, wiki_links, position, created_by, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $13,
                 (SELECT COALESCE(MAX(position) + 1, 0) FROM space_docs
                  WHERE space_id = $3 AND parent_id IS NOT DISTINCT FROM $4),
                 $12, $12)",
        id,
        place.board,
        place.space,
        place.parent,
        kind.name(),
        snapshot,
        kind.title(&value),
        kind.plain_text(&value),
        &kind.item_ids(&value),
        kind.size(&value),
        kind.summary(&value),
        by,
        &kind.wiki_links(&value),
    )
    .execute(&mut **tx)
    .await?;
    record_version(tx, id, &space_doc::version(doc), &kind.title(&value), by, false).await
}

/// Notes that `by` brought document `id` to `version`: their latest
/// version if they made it and saved within `VERSION_WINDOW_MINUTES`
/// (unless it's to be a version `apart`), or else a new one (dropping the
/// oldest past `MAX_VERSIONS`).
async fn record_version(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    version: &str,
    title: &str,
    by: Uuid,
    apart: bool,
) -> sqlx::Result<()> {
    if !apart && extend_version(tx, id, version, title, by).await? {
        return Ok(());
    }
    new_version(tx, id, version, title, by).await
}

/// `record_version`'s first half: their latest version, moved up to
/// `version`, if it's theirs and recent. (`save_as` does this in its own
/// statement.)
async fn extend_version(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    version: &str,
    title: &str,
    by: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE space_doc_versions v SET version = $2, title = $3, updated_at = clock_timestamp()
         WHERE v.id = (SELECT id FROM space_doc_versions WHERE doc_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1)
           AND v.edited_by = $4 AND v.updated_at > now() - make_interval(mins => $5)",
        id,
        version,
        title,
        by,
        VERSION_WINDOW_MINUTES,
    )
    .one(&mut **tx)
    .await
}

/// `record_version`'s second half: a new version (dropping the oldest past
/// `MAX_VERSIONS`).
async fn new_version(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    version: &str,
    title: &str,
    by: Uuid,
) -> sqlx::Result<()> {
    // `clock_timestamp`, so a version made in the same transaction as
    // another (a restore after a save) still comes after it.
    sqlx::query!(
        "INSERT INTO space_doc_versions (doc_id, version, title, edited_by, created_at, updated_at)
         VALUES ($1, $2, $3, $4, clock_timestamp(), clock_timestamp())",
        id,
        version,
        title,
        by,
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM space_doc_versions WHERE doc_id = $1 AND id NOT IN (
             SELECT id FROM space_doc_versions WHERE doc_id = $1 ORDER BY created_at DESC, id DESC LIMIT $2
         )",
        id,
        MAX_VERSIONS,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Saves what `open`'s document gained since it was opened, as one edit by
/// `by`, with what's kept from it for SQL. Nothing if it gained nothing.
pub async fn save(tx: &mut Transaction<'_, Postgres>, open: &mut Open, by: Uuid) -> sqlx::Result<()> {
    save_as(tx, open, by, false).await
}

/// `save`, as a version of its own if `apart` (`record_version`).
pub(crate) async fn save_as(
    tx: &mut Transaction<'_, Postgres>,
    open: &mut Open,
    by: Uuid,
    apart: bool,
) -> sqlx::Result<()> {
    if open.doc.oplog_vv() == open.opened_at {
        return Ok(());
    }
    let edit = open.doc.export(ExportMode::updates(&open.opened_at)).map_err(decode)?;
    open.head += 1;
    let value = space_doc::read(&open.doc);
    let kind = open.kind;
    let title = kind.title(&value);
    let version = space_doc::version(&open.doc);
    // The edit, the row and its latest version (`extend_version`) in one
    // statement: every push waits on it.
    let extended = sqlx::query!(
        r#"WITH edit AS (
               INSERT INTO space_doc_edits (doc_id, seq, edit, by_user) VALUES ($1, $2, $3, $7)
           ), doc AS (
               UPDATE space_docs SET head = $2, title = $4, plain_text = $5, item_ids = $6, size = $8,
                                     summary = $9, wiki_links = $13, updated_by = $7, updated_at = now()
               WHERE id = $1
           )
           UPDATE space_doc_versions v SET version = $10, title = $4, updated_at = clock_timestamp()
           WHERE NOT $11 AND v.id = (SELECT id FROM space_doc_versions WHERE doc_id = $1
                                     ORDER BY created_at DESC, id DESC LIMIT 1)
             AND v.edited_by = $7 AND v.updated_at > now() - make_interval(mins => $12)"#,
        open.id,
        open.head,
        edit,
        title,
        kind.plain_text(&value),
        &kind.item_ids(&value),
        by,
        kind.size(&value),
        kind.summary(&value),
        version,
        apart,
        VERSION_WINDOW_MINUTES,
        &kind.wiki_links(&value),
    )
    .one(&mut **tx)
    .await?;
    open.opened_at = open.doc.oplog_vv();
    if kind.record() {
        mirror(tx, open.id, kind, &value).await?;
    }
    if extended {
        return Ok(());
    }
    new_version(tx, open.id, &version, &title, by).await
}

/// Writes what a record's row keeps of its document (`Kind::record`): a
/// work item's title and description, which search, links and the inbox
/// read from the row. The row's own triggers tell the app.
async fn mirror(tx: &mut Transaction<'_, Postgres>, id: Uuid, kind: &dyn Kind, value: &Value) -> sqlx::Result<()> {
    if kind.name() == models::work_item::WORK_ITEM.name() {
        sqlx::query!(
            "UPDATE work_items SET title = $2, description = $3, updated_at = now() WHERE id = $1",
            id,
            kind.title(value),
            value["description"].as_str().unwrap_or_default(),
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// What became of a change.
#[derive(Debug, PartialEq)]
pub enum Saved {
    /// Kept (or already had): the document is at edit `head`, at `version`
    /// (`space_doc::version`).
    Kept { head: i64, version: String, value: Value },
    /// No such document there, or it (or its space or parent) is in the
    /// trash.
    Gone,
    /// Not taken, for this reason. An app starts over from the server's.
    Refused(String),
    /// Not taken: it takes things out, which its writer may not.
    Removes,
}

/// How `write` takes a whole document.
#[derive(Clone, Copy, Debug)]
pub struct WriteOpts<'a> {
    /// The version the writer read (`Read::version`): the edits are made
    /// from it, so what others changed since stays. `None`: from the
    /// document as it is now.
    pub base: Option<&'a str>,
    /// Whether the writer may take things out of the document (cards out
    /// of a deck): the app's Delete permission. If not, a write that would
    /// is `Saved::Removes`.
    pub may_remove: bool,
    /// Kept as a version of its own rather than run into the writer's
    /// latest (`record_version`): putting an old version back.
    pub apart: bool,
}

impl<'a> WriteOpts<'a> {
    /// From `base`, by someone who may take things out: an assistant's
    /// write, an import's.
    pub fn at(base: Option<&'a str>) -> Self {
        WriteOpts { base, may_remove: true, apart: false }
    }
}

/// Makes document `id` on `board` hold `value`, a whole document written
/// by `by` (an assistant, an import, an old version put back): checked by
/// its kind's rules, then made into edits from `opts.base`.
pub async fn write(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    mut value: Value,
    by: Uuid,
    opts: WriteOpts<'_>,
) -> sqlx::Result<Saved> {
    let mut tx = db.begin().await?;
    let Some(mut open) = open(&mut tx, board, id).await? else {
        return Ok(Saved::Gone);
    };
    if !open.live {
        return Ok(Saved::Gone);
    }
    let before = open.kind.item_ids(&space_doc::read(&open.doc));
    let shape = open.kind.shape();
    space_doc::fill_ids(shape, &mut value);
    let written = open.kind.parse(value).and_then(|value| {
        space_doc::check_value(shape, &value)?;
        match opts.base {
            Some(base) => space_doc::write_at(&open.doc, &space_doc::parse_version(base)?, shape, &value),
            None => space_doc::write(&open.doc, shape, &value),
        }
    });
    if let Err(err) = written {
        return Ok(Saved::Refused(err.0));
    }
    if !opts.may_remove && removes(&open, &before) {
        return Ok(Saved::Removes);
    }
    save_as(&mut tx, &mut open, by, opts.apart).await?;
    tx.commit().await?;
    Ok(Saved::Kept { head: open.head, version: space_doc::version(&open.doc), value: space_doc::read(&open.doc) })
}

/// Whether `open`'s document, changed, has lost any of the things (`Kind::item_ids`) it had.
pub(crate) fn removes(open: &Open, before: &[String]) -> bool {
    let after = open.kind.item_ids(&space_doc::read(&open.doc));
    before.iter().any(|id| !after.contains(id))
}

/// What became of a `change_open`.
#[derive(Debug, PartialEq)]
pub enum Changed<T> {
    Done(T),
    /// No such document of that kind there, or it (or its space or parent)
    /// is in the trash.
    Gone,
    /// Not made, for this reason: the change refused itself, or left the
    /// document breaking its kind's rules.
    Refused(String),
}

impl<T> Changed<T> {
    /// `None` if it's `Done`; else the same failure, as one with any answer
    /// type, to pass on: `if let Some(failed) = changed.failed() { return
    /// Ok(failed) }`.
    pub fn failed<U>(self) -> Option<Changed<U>> {
        match self {
            Changed::Done(_) => None,
            Changed::Gone => Some(Changed::Gone),
            Changed::Refused(why) => Some(Changed::Refused(why)),
        }
    }
}

/// The server's own change to a document already `open` in `tx` (the
/// caller has checked it's live and of its kind), by `by`: `edit` changes
/// its JSON (as `read` gives it), and the difference is kept as edits, so
/// it merges with everyone else's like theirs do. `edit` may refuse
/// (`Err`), and what it leaves must pass the kind's rules. Its answer
/// comes back with `Done`. Saved in `tx`, not committed; on anything but `Done` the
/// caller drops `tx`, as `open`'s document may be half changed.
pub async fn change_open<T>(
    tx: &mut Transaction<'_, Postgres>,
    open: &mut Open,
    by: Uuid,
    edit: impl FnOnce(&mut Value) -> Result<T, String>,
) -> sqlx::Result<Changed<T>> {
    let mut value = space_doc::read(&open.doc);
    let answer = match edit(&mut value) {
        Ok(answer) => answer,
        Err(why) => return Ok(Changed::Refused(why)),
    };
    let kind = open.kind;
    let shape = kind.shape();
    space_doc::fill_ids(shape, &mut value);
    let written = kind.parse(value).and_then(|value| {
        space_doc::check_value(shape, &value)?;
        space_doc::write(&open.doc, shape, &value)
    });
    if let Err(err) = written {
        return Ok(Changed::Refused(err.0));
    }
    save(tx, open, by).await?;
    Ok(Changed::Done(answer))
}

/// Makes `open`'s document (live and of its kind: `open_live`) hold
/// `value` whole, its kind's file type, by `by`: `change_open`, which see.
pub async fn replace<T: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    open: &mut Open,
    by: Uuid,
    value: &T,
) -> sqlx::Result<Changed<()>> {
    let value = serde_json::to_value(value).map_err(decode)?;
    change_open(tx, open, by, |now| {
        *now = value;
        Ok(())
    })
    .await
}

/// A document as it reads now.
#[derive(Debug)]
pub struct Read {
    pub kind: &'static dyn Kind,
    pub space: Uuid,
    pub parent: Option<Uuid>,
    pub value: Value,
    /// For writing it back (`write`'s `base`).
    pub version: String,
    /// Out of the trash, it, its space and its parent.
    pub live: bool,
    /// In the trash since then, itself (not with its space or parent).
    pub trashed_at: Option<DateTime<Utc>>,
    pub created_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Who changed it last; `None` if they've since deleted their account.
    pub updated_by: Option<PublicUser>,
}

/// Document `id` on `board` as JSON, without locking it. `None` if there's
/// no such document there. One statement, so its snapshot and edits are
/// of one moment however `fold` moves them (as in `states`).
pub async fn read(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Read>> {
    let Some(row) = sqlx::query!(
        r#"SELECT d.kind, d.space_id, d.parent_id, d.snapshot, d.trashed_at, d.created_at, d.updated_at,
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded
                        ORDER BY e.seq) AS "edits!",
                  (d.trashed_at IS NULL AND s.trashed_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM space_docs p WHERE p.id = d.parent_id AND p.trashed_at IS NOT NULL))
                  AS "live!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url,
                  e.id AS "e_id?", e.username AS e_username, e.avatar_url AS e_avatar_url
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           LEFT JOIN users u ON u.id = d.created_by
           LEFT JOIN users e ON e.id = d.updated_by
           WHERE d.board_id = $1 AND d.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let doc = assemble(&row.snapshot, &row.edits)?;
    Ok(Some(Read {
        kind: kind_named(&row.kind)?,
        space: row.space_id,
        parent: row.parent_id,
        value: space_doc::read(&doc),
        version: space_doc::version(&doc),
        live: row.live,
        trashed_at: row.trashed_at,
        created_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        created_at: row.created_at,
        updated_at: row.updated_at,
        updated_by: PublicUser::maybe(row.e_id, row.e_username, row.e_avatar_url),
    }))
}

/// `read`, if document `id` is of `kind`, with what it holds as `T`, its
/// kind's file type (taken out of `Read::value`, which is left `Null`).
/// One that doesn't read as that (which its kind's rules rule out) is an
/// error, not `None`.
pub async fn read_as<T: DeserializeOwned>(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
) -> sqlx::Result<Option<(T, Read)>> {
    let Some(mut read) = read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != kind.name() {
        return Ok(None);
    }
    let value = serde_json::from_value(read.value.take()).map_err(decode)?;
    Ok(Some((value, read)))
}

/// What an app that has edits up to `since` is missing (everything, for
/// `None`): the edits after it, or a snapshot and the edits after that if
/// it has nothing yet or those were folded away. `None` if there's no such
/// document there. Read as stored, so the server does no Loro work for it.
pub async fn state(db: &PgPool, board: Uuid, id: Uuid, since: Option<i64>) -> sqlx::Result<Option<DocState>> {
    let (mut states, _) = states(db, board, &[(id, since)], i64::MAX).await?;
    Ok(states.pop().map(|(_, state)| state))
}

/// `state` for each of `asked` on `board`, in that order, in one statement
/// however many there are: those that come to at most `budget` bytes
/// (the first whatever its size), and whether any were left for next time.
/// Those not on `board` are skipped.
///
/// One statement sees the database as of one moment, so each snapshot
/// goes with its edits even if `fold` swaps the one and deletes the others
/// meanwhile; no transaction (and its round trips) needed.
pub async fn states(
    db: &PgPool,
    board: Uuid,
    asked: &[(Uuid, Option<i64>)],
    budget: i64,
) -> sqlx::Result<(Vec<(Uuid, DocState)>, bool)> {
    let ids: Vec<Uuid> = asked.iter().map(|(id, _)| *id).collect();
    // -1 for nothing yet: below every `folded`, so never caught up.
    let since: Vec<i64> = asked.iter().map(|(_, since)| since.unwrap_or(-1)).collect();
    let rows = sqlx::query!(
        r#"WITH asked AS (
               SELECT d.id, w.n, d.head, d.folded, octet_length(d.snapshot) AS snapshot_bytes,
                      -- Caught up past the snapshot: only the edits after.
                      CASE WHEN w.since BETWEEN d.folded AND d.head THEN w.since END AS caught_up
               FROM unnest($2::uuid[], $3::int8[]) WITH ORDINALITY AS w (id, since, n)
               JOIN space_docs d ON d.id = w.id AND d.board_id = $1
           ),
           sized AS (
               SELECT a.*,
                      CASE WHEN a.caught_up IS NULL THEN a.snapshot_bytes ELSE 0 END
                      + (SELECT coalesce(sum(octet_length(e.edit)), 0) FROM space_doc_edits e
                         WHERE e.doc_id = a.id AND e.seq > coalesce(a.caught_up, a.folded)) AS bytes
               FROM asked a
           ),
           running AS (
               -- What comes before each, by a frame that stops short of
               -- it (`bytes` once, not twice: Postgres repeats it).
               SELECT s.*,
                      coalesce(sum(s.bytes) OVER (ORDER BY s.n ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0)
                          ::int8 AS before
               FROM sized s
           )
           SELECT r.id AS "id!", r.head AS "head!", r.before < $4::int8 AS "taken!",
                  CASE WHEN r.before < $4::int8 AND r.caught_up IS NULL THEN d.snapshot END AS "snapshot?",
                  ARRAY(SELECT e.edit FROM space_doc_edits e
                        WHERE r.before < $4::int8 AND e.doc_id = r.id AND e.seq > coalesce(r.caught_up, r.folded)
                        ORDER BY e.seq) AS "edits!"
           FROM running r JOIN space_docs d ON d.id = r.id
           ORDER BY r.n"#,
        board,
        &ids,
        &since,
        budget,
    )
    .fetch_all(db)
    .await?;
    let more = rows.iter().any(|row| !row.taken);
    let states = rows
        .into_iter()
        .filter(|row| row.taken)
        .map(|row| {
            let state = DocState {
                snapshot: row.snapshot.map(Bytes),
                edits: row.edits.into_iter().map(Bytes).collect(),
                head: row.head,
            };
            (row.id, state)
        })
        .collect();
    Ok((states, more))
}

/// Puts each long log of edits into its document's snapshot, at most
/// `FOLD_BATCH` documents. How many it folded.
pub async fn fold(db: &PgPool) -> sqlx::Result<usize> {
    let due =
        sqlx::query!("SELECT id, board_id FROM space_docs WHERE head - folded > $1 LIMIT $2", FOLD_AFTER, FOLD_BATCH)
            .fetch_all(db)
            .await?;
    let mut folded = 0;
    for row in due {
        let mut tx = db.begin().await?;
        let Some(open) = open(&mut tx, row.board_id, row.id).await? else {
            continue;
        };
        if open.head > open.folded {
            let snapshot = open.doc.export(ExportMode::Snapshot).map_err(decode)?;
            sqlx::query!("UPDATE space_docs SET snapshot = $2, folded = $3 WHERE id = $1", row.id, snapshot, open.head)
                .execute(&mut *tx)
                .await?;
            sqlx::query!("DELETE FROM space_doc_edits WHERE doc_id = $1 AND seq <= $2", row.id, open.head)
                .execute(&mut *tx)
                .await?;
            folded += 1;
        }
        tx.commit().await?;
    }
    Ok(folded)
}

/// A document as a list of files shows it.
#[derive(Debug)]
pub struct Listed {
    pub id: Uuid,
    pub space: Uuid,
    /// What it's in: a quiz's deck, the page a page is under.
    pub parent: Option<Uuid>,
    pub kind: &'static dyn Kind,
    pub title: String,
    pub updated_at: DateTime<Utc>,
}

/// The names of the kinds of document that are records' bodies
/// (`Kind::record`): listed with their rows, not as files.
fn records() -> Vec<String> {
    space_doc::kinds().iter().filter(|kind| kind.record()).map(|kind| kind.name().to_owned()).collect()
}

/// The documents out of the trash (and whose parent is) in `spaces`, all
/// on `board`, oldest first in each.
pub async fn listed(db: &PgPool, board: Uuid, spaces: &[Uuid]) -> sqlx::Result<Vec<Listed>> {
    let rows = sqlx::query!(
        "SELECT d.id, d.space_id, d.parent_id, d.kind, d.title, d.updated_at FROM space_docs d
         WHERE d.board_id = $1 AND d.space_id = ANY($2) AND d.trashed_at IS NULL AND d.kind <> ALL($3)
           AND NOT EXISTS (SELECT 1 FROM space_docs p WHERE p.id = d.parent_id AND p.trashed_at IS NOT NULL)
         ORDER BY d.space_id, d.position, d.created_at, d.id",
        board,
        spaces,
        &records(),
    )
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Listed {
                id: row.id,
                space: row.space_id,
                parent: row.parent_id,
                kind: kind_named(&row.kind)?,
                title: row.title,
                updated_at: row.updated_at,
            })
        })
        .collect()
}

/// Moves document `id`, of `kind`, to the trash, and everything under it
/// (a folder's contents, pages under a page, a deck's quizzes) with it, at
/// the same moment, which is how `restore` knows them. Those already there
/// keep their own. False if there's no such document, or it's there
/// already.
pub async fn trash<'c>(
    db: impl PgExecutor<'c>,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
    by: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query!(
        "WITH RECURSIVE sub AS (
             SELECT id FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = $3 AND trashed_at IS NULL
             UNION
             SELECT d.id FROM space_docs d JOIN sub ON d.parent_id = sub.id WHERE d.trashed_at IS NULL
         )
         UPDATE space_docs SET trashed_at = now(), trashed_by = $4 WHERE id IN (SELECT id FROM sub)",
        board,
        id,
        kind.name(),
        by,
    )
    .any(db)
    .await
}

/// Takes document `id`, of `kind`, out of the trash, with those under it
/// that went in with it (`trash`). One whose parent is still in the trash
/// comes back at the top of its space, unless it's bound to that parent (a
/// quiz to its deck). False if there's no such document there.
pub async fn restore<'c>(db: impl PgExecutor<'c>, board: Uuid, id: Uuid, kind: &dyn Kind) -> sqlx::Result<bool> {
    sqlx::query!(
        "WITH RECURSIVE root AS (
             SELECT id, trashed_at FROM space_docs
             WHERE board_id = $1 AND id = $2 AND kind = $3 AND trashed_at IS NOT NULL
         ),
         sub AS (
             SELECT id FROM root
             UNION
             SELECT d.id FROM space_docs d JOIN sub ON d.parent_id = sub.id
             WHERE d.trashed_at = (SELECT trashed_at FROM root)
         )
         UPDATE space_docs d
         SET trashed_at = NULL,
             trashed_by = NULL,
             parent_id = CASE
                 WHEN d.id = $2 AND $4 AND EXISTS (
                     SELECT 1 FROM space_docs up WHERE up.id = d.parent_id AND up.trashed_at IS NOT NULL
                 ) THEN NULL
                 ELSE d.parent_id
             END
         WHERE d.id IN (SELECT id FROM sub)",
        board,
        id,
        kind.name(),
        kind.parent().is_none(),
    )
    .any(db)
    .await
}

/// Deletes document `id`, of `kind`, for good, with what belongs to it.
/// Only from the trash, and not while what it's in is there too (it went
/// in with that, and goes with it): false otherwise.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid, kind: &dyn Kind) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM space_docs d WHERE board_id = $1 AND id = $2 AND kind = $3 AND trashed_at IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM space_docs p WHERE p.id = d.parent_id AND p.trashed_at IS NOT NULL)",
        board,
        id,
        kind.name(),
    )
    .one(db)
    .await
}

/// A document in the board's trash.
#[derive(Debug)]
pub struct Trashed {
    pub id: Uuid,
    pub kind: &'static dyn Kind,
    pub space: Uuid,
    pub space_title: String,
    /// What it's in or belongs to, with that's title.
    pub parent: Option<(Uuid, String)>,
    pub title: String,
    /// How many documents under it went in the trash with it.
    pub inside: i64,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}

/// The documents in the board's trash, of every kind but records' (which
/// go with their rows), most recently trashed first. Not those whose space
/// or parent is in the trash: they're in it with them. Nor those in a
/// space `viewer` can't see.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<Trashed>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.kind, d.space_id, s.title AS space_title, d.title, d.trashed_at AS "trashed_at!",
                  p.id AS "parent_id?", p.title AS "parent_title?",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url,
                  (WITH RECURSIVE sub AS (
                       SELECT c.id FROM space_docs c WHERE c.parent_id = d.id AND c.trashed_at = d.trashed_at
                       UNION
                       SELECT c.id FROM space_docs c JOIN sub ON c.parent_id = sub.id WHERE c.trashed_at = d.trashed_at
                   ) SELECT count(*) FROM sub) AS "inside!"
           FROM space_docs d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN space_docs p ON p.id = d.parent_id
           LEFT JOIN users u ON u.id = d.trashed_by
           WHERE d.board_id = $1 AND d.kind <> ALL($2) AND d.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND p.trashed_at IS NULL AND space_visible(s.id, s.private_to, s.members_only, $3)
           ORDER BY d.trashed_at DESC, d.id"#,
        board,
        &records(),
        viewer,
    )
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Trashed {
                id: row.id,
                kind: kind_named(&row.kind)?,
                space: row.space_id,
                space_title: row.space_title,
                parent: row.parent_id.zip(row.parent_title),
                title: row.title,
                inside: row.inside,
                trashed_at: row.trashed_at,
                trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            })
        })
        .collect()
}

/// Document `id`'s JSON, wherever it is, for callers that have already
/// worked out who may see it (a public deck, a link's preview). `None` if
/// there's no such document.
pub async fn value_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Value>> {
    Ok(values_of(db, &[id]).await?.pop().map(|(_, value)| value))
}

/// `value_of`, as `T`, its kind's file type.
pub async fn value_of_as<T: DeserializeOwned>(db: &PgPool, id: Uuid) -> sqlx::Result<Option<T>> {
    let value = value_of(db, id).await?;
    value.map(|value| serde_json::from_value(value).map_err(decode)).transpose()
}

/// Edit `seq` of document `doc`, as saved; `None` once it's folded into the
/// snapshot (or there's no such edit).
pub async fn edit(db: &PgPool, doc: Uuid, seq: i64) -> sqlx::Result<Option<Vec<u8>>> {
    sqlx::query_scalar!("SELECT edit FROM space_doc_edits WHERE doc_id = $1 AND seq = $2", doc, seq)
        .fetch_optional(db)
        .await
}

/// `value_of` for each of `ids` there is, in one statement (each
/// snapshot with its edits, as in `states`), in no particular order.
pub async fn values_of(db: &PgPool, ids: &[Uuid]) -> sqlx::Result<Vec<(Uuid, Value)>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.snapshot,
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded
                        ORDER BY e.seq) AS "edits!"
           FROM space_docs d WHERE d.id = ANY($1)"#,
        ids,
    )
    .fetch_all(db)
    .await?;
    rows.into_iter().map(|row| Ok((row.id, space_doc::read(&assemble(&row.snapshot, &row.edits)?)))).collect()
}

/// A document as a board history snapshot keeps it (`history::scope`): its
/// row's own columns and what it reads as.
#[derive(Debug)]
pub struct Kept {
    pub id: Uuid,
    pub place: Place,
    pub kind: String,
    pub value: Value,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub trashed_at: Option<DateTime<Utc>>,
    pub trashed_by: Option<Uuid>,
    /// Where it sat among its siblings, if the snapshot says.
    pub position: Option<i32>,
}

/// Brings a document back to how `kept` has it (restoring a board's
/// history), by `by`. Its content is written as a new edit, so apps
/// holding a later version take the restore in rather than undo it; one
/// that's gone is made again. Content its kind no longer takes is left as
/// it is (logged); where it is and whether it's in the trash still go back.
pub async fn bring_back(tx: &mut Transaction<'_, Postgres>, kept: &Kept, by: Uuid) -> sqlx::Result<()> {
    let kind = kind_named(&kept.kind)?;
    let value = kind.parse(kept.value.clone()).and_then(|value| {
        space_doc::check_value(kind.shape(), &value)?;
        Ok(value)
    });
    match open(tx, kept.place.board, kept.id).await? {
        Some(mut open) => {
            match value {
                Ok(value) if open.kind.name() == kind.name() => {
                    space_doc::write(&open.doc, kind.shape(), &value).map_err(decode)?;
                    save(tx, &mut open, by).await?;
                }
                Ok(_) => tracing::warn!(doc = %kept.id, "a snapshot's document is of another kind now; content left"),
                Err(err) => tracing::warn!(doc = %kept.id, "a snapshot's document no longer fits its kind: {}", err.0),
            }
            sqlx::query!(
                "UPDATE space_docs SET space_id = $2, parent_id = $3, trashed_at = $4, trashed_by = $5,
                                       position = COALESCE($6, position)
                 WHERE id = $1",
                kept.id,
                kept.place.space,
                kept.place.parent,
                kept.trashed_at,
                kept.trashed_by,
                kept.position,
            )
            .execute(&mut **tx)
            .await?;
        }
        None => {
            let value = match value {
                Ok(value) => value,
                Err(err) => {
                    tracing::warn!(doc = %kept.id, "a snapshot's document no longer fits its kind: {}", err.0);
                    return Ok(());
                }
            };
            create(tx, kept.place, kept.id, kind, &value, by).await?;
            sqlx::query!(
                "UPDATE space_docs SET created_by = $2, created_at = $3, trashed_at = $4, trashed_by = $5,
                                       position = COALESCE($6, position)
                 WHERE id = $1",
                kept.id,
                kept.created_by,
                kept.created_at,
                kept.trashed_at,
                kept.trashed_by,
                kept.position,
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// A document as its space lists it, with its JSON.
#[derive(Debug)]
pub struct Listing {
    pub id: Uuid,
    pub space: Uuid,
    /// The folder it's in.
    pub parent: Option<Uuid>,
    pub value: Value,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
}

/// The documents of `kind` in `space`, but those in the trash, oldest
/// first, each with its JSON (for thumbnails). Empty if the space isn't
/// one of the board's. One statement, each snapshot with its edits.
pub async fn of_kind(db: &PgPool, board: Uuid, space: Uuid, kind: &dyn Kind) -> sqlx::Result<Vec<Listing>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.snapshot, d.updated_at,
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded
                        ORDER BY e.seq) AS "edits!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM space_docs d
           LEFT JOIN users u ON u.id = d.updated_by
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.kind = $3 AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        board,
        space,
        kind.name(),
    )
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Listing {
                id: row.id,
                space: row.space_id,
                parent: row.parent_id,
                value: space_doc::read(&assemble(&row.snapshot, &row.edits)?),
                updated_at: row.updated_at,
                updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            })
        })
        .collect()
}

pub use models::space_doc::Version;

/// Document `id`'s history on `board`, newest first (the first being how
/// it is now, unless someone's changed it some other way since). `None`
/// if there's no such document there.
pub async fn versions(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Vec<Version>>> {
    if board_of(db, id).await? != Some(board) {
        return Ok(None);
    }
    let rows = sqlx::query!(
        r#"SELECT v.id, v.title, v.created_at, v.updated_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM space_doc_versions v LEFT JOIN users u ON u.id = v.edited_by
           WHERE v.doc_id = $1
           ORDER BY v.created_at DESC, v.id DESC"#,
        id,
    )
    .fetch_all(db)
    .await?;
    Ok(Some(
        rows.into_iter()
            .map(|row| Version {
                id: row.id,
                title: row.title,
                edited_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect(),
    ))
}

/// Document `id` as it read at version `version` of its history, with the
/// one before it (`None` for the first): what it was, and what that
/// version changed it from. `None` if there's no such document or version.
pub async fn at_version(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    version: Uuid,
) -> sqlx::Result<Option<(Version, Value, Option<Value>)>> {
    let Some(history) = versions(db, board, id).await? else {
        return Ok(None);
    };
    let Some(at) = history.iter().position(|v| v.id == version) else {
        return Ok(None);
    };
    let marks: Vec<String> = sqlx::query_scalar!(
        "SELECT version FROM space_doc_versions WHERE id = ANY($1) ORDER BY created_at DESC, id DESC",
        &history[at..(at + 2).min(history.len())].iter().map(|v| v.id).collect::<Vec<_>>(),
    )
    .fetch_all(db)
    .await?;
    // One statement, so the snapshot and its edits are of one moment.
    let row = sqlx::query!(
        r#"SELECT d.snapshot,
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded
                        ORDER BY e.seq) AS "edits!"
           FROM space_docs d WHERE d.id = $1"#,
        id,
    )
    .fetch_one(db)
    .await?;
    let doc = assemble(&row.snapshot, &row.edits)?;
    let read_at = |mark: &str| -> sqlx::Result<Value> {
        let frontiers = space_doc::parse_version(mark).map_err(decode)?;
        let then = doc.fork_at(&frontiers).map_err(decode)?;
        Ok(space_doc::read(&then))
    };
    let value = read_at(&marks[0])?;
    let before = marks.get(1).map(|mark| read_at(mark)).transpose()?;
    Ok(Some((history[at].clone(), value, before)))
}

/// Moves document `id`, of `kind`, into `space` (`None`: its own), under
/// `parent` there (a folder, or for kinds that nest another of its kind;
/// `None` for the top of it), just before `before` there, or last if that's
/// `None` (or isn't there). Siblings of every kind share one order. What's
/// under it goes along, into the other space too. Where a document sits is
/// its row's, not its content's, so this is no edit. False, and nothing
/// changed, if there's no such document, it (or its space) is in the
/// trash, it's bound to its parent (a quiz, to its deck) or a record's,
/// `space` is gone, in the trash or doesn't hold the kind of it or of
/// something under it (`Kind::spaces`), or `parent` can't take it
/// (`space_doc::goes_under`): out of the trash in that space, and not it
/// itself or one under it.
pub async fn place(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
    space: Option<Uuid>,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> sqlx::Result<bool> {
    // Moves on one board take turns, so they can't interleave their
    // renumbering or, between them, make a loop.
    let mut tx = super::boards::lock_board(db, board).await?;
    let placed = place_in(&mut tx, board, id, kind, space, parent, before).await?;
    tx.commit().await?;
    Ok(placed)
}

/// The kinds `place` never moves, and that aren't among the siblings it
/// orders: those bound to a parent and records' bodies.
fn unplaced() -> Vec<String> {
    let kinds = space_doc::kinds().iter().filter(|kind| kind.parent().is_some() || kind.record());
    kinds.map(|kind| kind.name().to_owned()).collect()
}

/// `place`, in `tx`, which holds the board (`boards::lock_board`).
pub(crate) async fn place_in(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    id: Uuid,
    kind: &dyn Kind,
    space: Option<Uuid>,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> sqlx::Result<bool> {
    if kind.parent().is_some() || kind.record() {
        return Ok(false);
    }
    let from = sqlx::query_scalar!(
        "SELECT d.space_id FROM space_docs d JOIN spaces s ON s.id = d.space_id
         WHERE d.board_id = $1 AND d.id = $2 AND d.kind = $3 AND d.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        id,
        kind.name(),
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(from) = from else {
        return Ok(false);
    };
    let space = space.unwrap_or(from);
    // Into another space: it and everything under it, in the trash too (so
    // what's restored comes back beside it), checked before anything's
    // written, as a move turned down changes nothing.
    let moving = if space == from {
        None
    } else {
        let Some(tree) = moving_tree(tx, board, id, space).await? else {
            return Ok(false);
        };
        Some(tree)
    };
    if let Some(parent) = parent {
        let parent_kind = sqlx::query_scalar!(
            "WITH RECURSIVE sub AS (
                 SELECT id FROM space_docs WHERE id = $1
                 UNION
                 SELECT d.id FROM space_docs d JOIN sub ON d.parent_id = sub.id
             )
             SELECT kind FROM space_docs
             WHERE id = $2 AND space_id = $3 AND trashed_at IS NULL AND id NOT IN (SELECT id FROM sub)",
            id,
            parent,
            space,
        )
        .fetch_optional(&mut **tx)
        .await?;
        let fits =
            parent_kind.and_then(|name| space_doc::kind(&name)).is_some_and(|up| space_doc::goes_under(kind, up));
        if !fits {
            return Ok(false);
        }
    }
    let mut order = sqlx::query_scalar!(
        "SELECT id FROM space_docs
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND id <> $3 AND trashed_at IS NULL
           AND kind <> ALL($4)
         ORDER BY position, created_at, id",
        space,
        parent,
        id,
        &unplaced(),
    )
    .fetch_all(&mut **tx)
    .await?;
    models::order::insert_before(&mut order, id, |other| Some(*other) == before);
    if let Some(tree) = moving {
        sqlx::query!("UPDATE space_docs SET space_id = $2 WHERE id = ANY($1)", &tree, space).execute(&mut **tx).await?;
        // A wiki whose home page leaves opens at its first page instead, as
        // when its home page is in the trash (`spaces::find`).
        sqlx::query!("UPDATE spaces SET home_page_id = NULL WHERE id = $1 AND home_page_id = ANY($2)", from, &tree)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query!("UPDATE space_docs SET parent_id = $2 WHERE id = $1 AND parent_id IS DISTINCT FROM $2", id, parent)
        .execute(&mut **tx)
        .await?;
    sqlx::query!(
        "UPDATE space_docs d SET position = o.position::int
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
         WHERE d.space_id = $1 AND d.id = o.id AND d.position <> o.position",
        space,
        &order,
    )
    .execute(&mut **tx)
    .await?;
    Ok(true)
}

/// Document `id` and everything under it, if they can all go in `space`:
/// one out of the trash on `board` that holds each of their kinds
/// (`Kind::spaces`).
async fn moving_tree(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    id: Uuid,
    space: Uuid,
) -> sqlx::Result<Option<Vec<Uuid>>> {
    let to = super::spaces::find(&mut **tx, board, space).await?;
    let Some((to, None)) = to else {
        return Ok(None);
    };
    let tree = sqlx::query!(
        r#"WITH RECURSIVE sub AS (
               SELECT id, kind FROM space_docs WHERE id = $1
               UNION
               SELECT d.id, d.kind FROM space_docs d JOIN sub ON d.parent_id = sub.id
           )
           SELECT id AS "id!", kind AS "kind!" FROM sub"#,
        id,
    )
    .fetch_all(&mut **tx)
    .await?;
    let fits = tree.iter().all(|doc| space_doc::kind(&doc.kind).is_some_and(|kind| kind.spaces().contains(&to.kind)));
    Ok(fits.then(|| tree.into_iter().map(|doc| doc.id).collect()))
}
