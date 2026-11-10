//! Space documents (`models::space_doc`): decks and quizzes now, the rest
//! of what spaces hold to follow. Each is a Loro document saved as a
//! snapshot up to edit `folded` (`space_docs`) and the edits after it
//! (`space_doc_edits`), folded in now and then (`fold`).
//!
//! The row also keeps what SQL reads (`title`, `plain_text`), taken from
//! the document by its kind with every edit, in the same transaction.
//! Nothing writes them any other way.
//!
//! Every change goes through `open`, which locks the row, so edits, the
//! snapshot and what's kept for SQL move together. Apps send raw Loro
//! edits (`push`), checked by `space_doc::accept`; assistants and imports
//! write whole documents (`write`), made into edits from the version they
//! read. See docs/plans/document-store.md.

use loro::{ExportMode, LoroDoc, VersionVector};
use models::{
    collab::Bytes,
    space_doc::{self, DocState, Kind},
};
use serde_json::Value;
use sqlx::{PgConnection, PgPool, Postgres, Transaction, types::Uuid};

/// How many edits a document's log runs to past its snapshot before `fold`
/// puts them in it.
pub const FOLD_AFTER: i64 = 200;
/// How many documents one `fold` does at most.
const FOLD_BATCH: i64 = 100;

/// A stored document that doesn't read back, which shouldn't happen.
fn corrupt(err: impl ToString) -> sqlx::Error {
    sqlx::Error::Decode(err.to_string().into())
}

fn kind_named(name: &str) -> sqlx::Result<&'static dyn Kind> {
    space_doc::kind(name).ok_or_else(|| corrupt(format!("no kind of space document called {name}")))
}

/// The board document `id` is on, if there's one.
pub async fn board_of(db: &PgPool, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT board_id FROM space_docs WHERE id = $1", id).fetch_optional(db).await
}

/// A document, open in a transaction that holds its row.
pub struct Open {
    pub id: Uuid,
    pub doc: LoroDoc,
    pub kind: &'static dyn Kind,
    pub space: Uuid,
    pub head: i64,
    folded: i64,
    /// Out of the trash, it and its space.
    pub live: bool,
    /// What it held when opened: anything past this is new.
    opened_at: VersionVector,
}

/// Its snapshot with the edits after `folded` taken in.
async fn load(conn: &mut PgConnection, id: Uuid, snapshot: &[u8], folded: i64) -> sqlx::Result<LoroDoc> {
    let doc = space_doc::load(snapshot).map_err(corrupt)?;
    let edits =
        sqlx::query_scalar!("SELECT edit FROM space_doc_edits WHERE doc_id = $1 AND seq > $2 ORDER BY seq", id, folded)
            .fetch_all(&mut *conn)
            .await?;
    if !edits.is_empty() {
        doc.import_batch(&edits).map_err(corrupt)?;
    }
    Ok(doc)
}

/// Opens document `id` on `board` in `tx`, locking its row. `None` if
/// there's no such document there.
pub async fn open(tx: &mut Transaction<'_, Postgres>, board: Uuid, id: Uuid) -> sqlx::Result<Option<Open>> {
    let Some(row) = sqlx::query!(
        r#"SELECT d.kind, d.space_id, d.snapshot, d.folded, d.head,
                  (d.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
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
    let doc = load(tx, id, &row.snapshot, row.folded).await?;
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

/// Makes document `id`, of `kind`, in `space` on `board`, holding `value`
/// (as `Kind::parse` gave it), by `by`.
pub async fn create(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    id: Uuid,
    kind: &dyn Kind,
    value: &Value,
    by: Uuid,
) -> sqlx::Result<()> {
    let doc = space_doc::new_doc();
    space_doc::check_value(kind.shape(), value).map_err(corrupt)?;
    space_doc::write(&doc, kind.shape(), value).map_err(corrupt)?;
    let snapshot = doc.export(ExportMode::Snapshot).map_err(corrupt)?;
    let value = space_doc::read(&doc);
    sqlx::query!(
        "INSERT INTO space_docs (id, board_id, space_id, kind, snapshot, title, plain_text, created_by, updated_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)",
        id,
        board,
        space,
        kind.name(),
        snapshot,
        kind.title(&value),
        kind.plain_text(&value),
        by,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Saves what `open`'s document gained since it was opened, as one edit by
/// `by`, with what's kept from it for SQL. Nothing if it gained nothing.
pub async fn save(tx: &mut Transaction<'_, Postgres>, open: &mut Open, by: Uuid) -> sqlx::Result<()> {
    let edit = open.doc.export(ExportMode::updates(&open.opened_at)).map_err(corrupt)?;
    if open.doc.oplog_vv() == open.opened_at {
        return Ok(());
    }
    open.head += 1;
    sqlx::query!(
        "INSERT INTO space_doc_edits (doc_id, seq, edit, by_user) VALUES ($1, $2, $3, $4)",
        open.id,
        open.head,
        edit,
        by,
    )
    .execute(&mut **tx)
    .await?;
    let value = space_doc::read(&open.doc);
    sqlx::query!(
        "UPDATE space_docs SET head = $2, title = $3, plain_text = $4, updated_by = $5, updated_at = now()
         WHERE id = $1",
        open.id,
        open.head,
        open.kind.title(&value),
        open.kind.plain_text(&value),
        by,
    )
    .execute(&mut **tx)
    .await?;
    open.opened_at = open.doc.oplog_vv();
    Ok(())
}

/// What became of a change.
#[derive(Debug, PartialEq)]
pub enum Saved {
    /// Kept (or already had): the document is at edit `head`, at `version`
    /// (`space_doc::version`).
    Kept { head: i64, version: String },
    /// No such document there, or it (or its space) is in the trash.
    Gone,
    /// Not taken, for this reason. An app starts over from the server's.
    Refused(String),
}

/// Takes `edit` (raw Loro, from an app) into document `id` on `board`, by
/// `by`, if `space_doc::accept` lets it in.
pub async fn push(db: &PgPool, board: Uuid, id: Uuid, edit: &[u8], by: Uuid) -> sqlx::Result<Saved> {
    let mut tx = db.begin().await?;
    let Some(mut open) = open(&mut tx, board, id).await? else {
        return Ok(Saved::Gone);
    };
    if !open.live {
        return Ok(Saved::Gone);
    }
    if let Err(err) = space_doc::accept(&open.doc, open.kind, edit) {
        return Ok(Saved::Refused(err.0));
    }
    save(&mut tx, &mut open, by).await?;
    tx.commit().await?;
    Ok(Saved::Kept { head: open.head, version: space_doc::version(&open.doc) })
}

/// Makes document `id` on `board` hold `value`, a whole document written
/// by `by` (an assistant, an import): checked by its kind's rules, then
/// made into edits from `base` (the version the writer read), so what
/// others changed since stays. Without a `base` the edits are made from
/// the document as it is now.
pub async fn write(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    base: Option<&str>,
    mut value: Value,
    by: Uuid,
) -> sqlx::Result<Saved> {
    let mut tx = db.begin().await?;
    let Some(mut open) = open(&mut tx, board, id).await? else {
        return Ok(Saved::Gone);
    };
    if !open.live {
        return Ok(Saved::Gone);
    }
    let shape = open.kind.shape();
    space_doc::fill_ids(shape, &mut value);
    let written = open.kind.parse(value).and_then(|value| {
        space_doc::check_value(shape, &value)?;
        match base {
            Some(base) => space_doc::write_at(&open.doc, &space_doc::parse_version(base)?, shape, &value),
            None => space_doc::write(&open.doc, shape, &value),
        }
    });
    if let Err(err) = written {
        return Ok(Saved::Refused(err.0));
    }
    save(&mut tx, &mut open, by).await?;
    tx.commit().await?;
    Ok(Saved::Kept { head: open.head, version: space_doc::version(&open.doc) })
}

/// A document as it reads now.
#[derive(Debug)]
pub struct Read {
    pub kind: &'static dyn Kind,
    pub space: Uuid,
    pub value: Value,
    /// For writing it back (`write`'s `base`).
    pub version: String,
    pub live: bool,
}

/// Document `id` on `board` as JSON, without locking it. `None` if there's
/// no such document there.
pub async fn read(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Read>> {
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    let Some(row) = sqlx::query!(
        r#"SELECT d.kind, d.space_id, d.snapshot, d.folded,
                  (d.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.id = $2"#,
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    let doc = load(&mut tx, id, &row.snapshot, row.folded).await?;
    tx.commit().await?;
    Ok(Some(Read {
        kind: kind_named(&row.kind)?,
        space: row.space_id,
        value: space_doc::read(&doc),
        version: space_doc::version(&doc),
        live: row.live,
    }))
}

/// What an app that has edits up to `since` is missing (everything, for
/// `None`): the edits after it, or a snapshot and the edits after that if
/// it has nothing yet or those were folded away. `None` if there's no such
/// document there. Read as stored, so the server does no Loro work for it.
pub async fn state(db: &PgPool, board: Uuid, id: Uuid, since: Option<i64>) -> sqlx::Result<Option<DocState>> {
    let mut tx = db.begin().await?;
    // `fold` swaps the snapshot and deletes edits in one go: read both as
    // of one moment.
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    let Some(row) = sqlx::query!("SELECT folded, head FROM space_docs WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(None);
    };
    let caught_up = since.filter(|since| (row.folded..=row.head).contains(since));
    let snapshot = match caught_up {
        Some(_) => None,
        None => Some(Bytes(
            sqlx::query_scalar!("SELECT snapshot FROM space_docs WHERE id = $1", id).fetch_one(&mut *tx).await?,
        )),
    };
    let after = caught_up.unwrap_or(row.folded);
    let edits =
        sqlx::query_scalar!("SELECT edit FROM space_doc_edits WHERE doc_id = $1 AND seq > $2 ORDER BY seq", id, after)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(Bytes)
            .collect();
    tx.commit().await?;
    Ok(Some(DocState { snapshot, edits, head: row.head }))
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
            let snapshot = open.doc.export(ExportMode::Snapshot).map_err(corrupt)?;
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
    pub kind: &'static dyn Kind,
    pub title: String,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// The documents out of the trash in `spaces` (all on `board`), oldest
/// first in each.
pub async fn listed(db: &PgPool, board: Uuid, spaces: &[Uuid]) -> sqlx::Result<Vec<Listed>> {
    let rows = sqlx::query!(
        "SELECT id, space_id, kind, title, updated_at FROM space_docs
         WHERE board_id = $1 AND space_id = ANY($2) AND trashed_at IS NULL
         ORDER BY space_id, created_at, id",
        board,
        spaces,
    )
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Listed {
                id: row.id,
                space: row.space_id,
                kind: kind_named(&row.kind)?,
                title: row.title,
                updated_at: row.updated_at,
            })
        })
        .collect()
}
