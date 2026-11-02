//! Text edited together (`models::collab`): pages' bodies, LaTeX documents'
//! text files and work items' descriptions, each a shared document whose
//! edits are kept in order after a snapshot (`docs`, `doc_edits`), taken in
//! from editors (`push`), handed out (`state`, `pull`), and folded into the
//! snapshot now and then (`fold`).
//!
//! What holds the text (`Owner`: the page, the file, the item) keeps it as
//! plain text too (`board_pages.body`, ...), which everything else reads.
//! Each edit that lands writes it in the same transaction. Anything that
//! writes it some other way (an assistant, restoring a revision, an older
//! app, an upload) moves the owner's `version` past the one the document
//! last matched, and the next time anyone opens or pulls it (`open`) the
//! difference is made into an edit by the server, so it merges with
//! everyone's typing instead of replacing it. Only the server makes a
//! document from text (`PageDoc::from_text`), so the text is never put in
//! twice.
//!
//! Every write goes through `open`, which locks the owner's row first, so
//! the edits, the document and the text always move together.
//!
//! A new kind of text to edit together is a `doc_kind` value, an `Owner`
//! variant with its queries (find and lock it, its version, write its
//! text), and `collab::DocKind` and `DocOf` variants for the wire.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use models::collab::{Bytes, DocKind as Kind, DocState, MAX_UPDATE, PageDoc, Pulled, Pushed};

/// How many edits a document's log runs to past its snapshot before `fold`
/// puts them in it.
pub const FOLD_AFTER: i64 = 200;
/// How many documents one `fold` does at most.
const FOLD_BATCH: i64 = 100;

/// What holds a document's text, with what it's found within.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A page's body, on `board`.
    Page { board: Uuid, page: Uuid },
    /// A text file of LaTeX document `doc`.
    LatexFile { doc: Uuid, file: Uuid },
    /// A work item's description, on `board`.
    WorkItem { board: Uuid, item: Uuid },
}

/// The owner's row, locked: its text and what's needed with it.
struct Held {
    text: String,
    version: i32,
    /// Who wrote it last, for an edit made from text written some other way.
    by: Option<Uuid>,
    /// Out of the trash, it and its space.
    live: bool,
    updated_at: DateTime<Utc>,
}

impl Owner {
    fn id(self) -> Uuid {
        match self {
            Owner::Page { page, .. } => page,
            Owner::LatexFile { file, .. } => file,
            Owner::WorkItem { item, .. } => item,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Owner::Page { .. } => Kind::Page,
            Owner::LatexFile { .. } => Kind::LatexFile,
            Owner::WorkItem { .. } => Kind::WorkItem,
        }
    }

    fn scope(self) -> Uuid {
        match self {
            Owner::Page { board, .. } | Owner::WorkItem { board, .. } => board,
            Owner::LatexFile { doc, .. } => doc,
        }
    }

    fn from_row(kind: Kind, scope: Uuid, id: Uuid) -> Owner {
        match kind {
            Kind::Page => Owner::Page { board: scope, page: id },
            Kind::LatexFile => Owner::LatexFile { doc: scope, file: id },
            Kind::WorkItem => Owner::WorkItem { board: scope, item: id },
        }
    }

    /// Its row, locked; `None` if there's no such thing where it's said
    /// to be.
    async fn lock(self, tx: &mut Transaction<'_, Postgres>) -> sqlx::Result<Option<Held>> {
        Ok(match self {
            Owner::Page { board, page } => sqlx::query!(
                r#"SELECT p.body, p.version, p.updated_by, p.updated_at,
                          (p.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
                   FROM board_pages p JOIN spaces s ON s.id = p.space_id
                   WHERE p.board_id = $1 AND p.id = $2
                   FOR UPDATE OF p"#,
                board,
                page,
            )
            .fetch_optional(&mut **tx)
            .await?
            .map(|row| Held { text: row.body, version: row.version, by: row.updated_by, live: row.live, updated_at: row.updated_at }),
            Owner::LatexFile { doc, file } => sqlx::query!(
                r#"SELECT f.body AS "body!", f.version, f.updated_by, f.updated_at,
                          (d.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
                   FROM latex_files f JOIN latex_docs d ON d.id = f.doc_id JOIN spaces s ON s.id = d.space_id
                   WHERE f.doc_id = $1 AND f.id = $2 AND f.body IS NOT NULL
                   FOR UPDATE OF f"#,
                doc,
                file,
            )
            .fetch_optional(&mut **tx)
            .await?
            .map(|row| Held { text: row.body, version: row.version, by: row.updated_by, live: row.live, updated_at: row.updated_at }),
            Owner::WorkItem { board, item } => sqlx::query!(
                r#"SELECT w.description, w.version, w.updated_at,
                          (w.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
                   FROM work_items w JOIN spaces s ON s.id = w.space_id
                   WHERE w.board_id = $1 AND w.id = $2
                   FOR UPDATE OF w"#,
                board,
                item,
            )
            .fetch_optional(&mut **tx)
            .await?
            .map(|row| Held { text: row.description, version: row.version, by: None, live: row.live, updated_at: row.updated_at }),
        })
    }

    /// Its text's version now, without locking; `None` if there's no such
    /// thing where it's said to be.
    async fn version(self, db: &PgPool) -> sqlx::Result<Option<i32>> {
        match self {
            Owner::Page { board, page } => {
                sqlx::query_scalar!("SELECT version FROM board_pages WHERE board_id = $1 AND id = $2", board, page)
                    .fetch_optional(db)
                    .await
            }
            Owner::LatexFile { doc, file } => {
                sqlx::query_scalar!(
                    "SELECT version FROM latex_files WHERE doc_id = $1 AND id = $2 AND body IS NOT NULL",
                    doc,
                    file
                )
                .fetch_optional(db)
                .await
            }
            Owner::WorkItem { board, item } => {
                sqlx::query_scalar!("SELECT version FROM work_items WHERE board_id = $1 AND id = $2", board, item)
                    .fetch_optional(db)
                    .await
            }
        }
    }

    /// Writes its text as the document now reads, by `by`: the new version,
    /// and when it changed. With what else goes with a write: a page's
    /// revision, a LaTeX document's last change.
    async fn write(self, tx: &mut Transaction<'_, Postgres>, text: &str, by: Uuid) -> sqlx::Result<(i32, DateTime<Utc>)> {
        match self {
            Owner::Page { page, .. } => {
                let row = sqlx::query!(
                    "UPDATE board_pages SET body = $2, updated_by = $3 WHERE id = $1 RETURNING version, updated_at",
                    page,
                    text,
                    by,
                )
                .fetch_one(&mut **tx)
                .await?;
                super::pages::record(tx, page, by, true).await?;
                Ok((row.version, row.updated_at))
            }
            Owner::LatexFile { doc, file } => {
                let row = sqlx::query!(
                    "UPDATE latex_files SET body = $2, updated_by = $3 WHERE id = $1 RETURNING version, updated_at",
                    file,
                    text,
                    by,
                )
                .fetch_one(&mut **tx)
                .await?;
                super::latex::touch(tx, doc, by).await?;
                Ok((row.version, row.updated_at))
            }
            Owner::WorkItem { item, .. } => {
                let row = sqlx::query!(
                    "UPDATE work_items SET description = $2 WHERE id = $1 RETURNING version, updated_at",
                    item,
                    text,
                )
                .fetch_one(&mut **tx)
                .await?;
                Ok((row.version, row.updated_at))
            }
        }
    }
}

/// What became of an edit.
#[derive(Debug)]
pub enum Push {
    Kept(Pushed),
    /// No such thing where it's said to be, or it (or its space) is in the
    /// trash.
    Gone,
    /// Not taken, for this reason: not an edit of this document, or it
    /// would make the text too long. The editor starts over from the
    /// server's.
    Refused(String),
}

/// A document, open in a transaction that holds its owner's row.
struct Open {
    doc: PageDoc,
    head: i64,
    folded: i64,
    held: Held,
}

/// A stored document that doesn't read back, which shouldn't happen.
fn corrupt(err: models::collab::BadUpdate) -> sqlx::Error {
    sqlx::Error::Decode(err.to_string().into())
}

/// Opens `owner`'s document in `tx`, locking the owner: made from its text
/// if it hasn't one yet, and with text written some other way since made
/// into an edit. `None` if there's no such owner.
async fn open(tx: &mut Transaction<'_, Postgres>, owner: Owner) -> sqlx::Result<Option<Open>> {
    let Some(held) = owner.lock(tx).await? else {
        return Ok(None);
    };
    let id = owner.id();
    let stored = sqlx::query!("SELECT snapshot, folded, head, version FROM docs WHERE owner = $1 FOR UPDATE", id)
        .fetch_optional(&mut **tx)
        .await?;
    let Some(stored) = stored else {
        // Its first: the text as it is, made by the server alone.
        let doc = PageDoc::from_text(&held.text);
        sqlx::query!(
            "INSERT INTO docs (owner, kind, scope, snapshot, version) VALUES ($1, $2, $3, $4, $5)",
            id,
            owner.kind() as Kind,
            owner.scope(),
            doc.state(),
            held.version,
        )
        .execute(&mut **tx)
        .await?;
        return Ok(Some(Open { doc, head: 0, folded: 0, held }));
    };
    let mut doc = PageDoc::from_state(&stored.snapshot).map_err(corrupt)?;
    let edits = sqlx::query_scalar!("SELECT edit FROM doc_edits WHERE owner = $1 AND seq > $2 ORDER BY seq", id, stored.folded)
        .fetch_all(&mut **tx)
        .await?;
    for edit in &edits {
        doc.apply(edit).map_err(corrupt)?;
    }
    let mut open = Open { doc, head: stored.head, folded: stored.folded, held };
    if stored.version != open.held.version {
        // Written some other way since: the difference, as an edit.
        if let Some(edit) = open.doc.edit_to(&open.held.text) {
            open.head += 1;
            add_edit(tx, id, open.head, &edit, open.held.by).await?;
        }
        sqlx::query!("UPDATE docs SET head = $2, version = $3 WHERE owner = $1", id, open.head, open.held.version)
            .execute(&mut **tx)
            .await?;
    }
    Ok(Some(open))
}

async fn add_edit(tx: &mut Transaction<'_, Postgres>, owner: Uuid, seq: i64, edit: &[u8], by: Option<Uuid>) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO doc_edits (owner, seq, edit, by_user) VALUES ($1, $2, $3, $4)", owner, seq, edit, by)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// The whole document, for an editor opening it. `None` if there's no such
/// owner.
pub async fn state(db: &PgPool, owner: Owner) -> sqlx::Result<Option<DocState>> {
    let mut tx = db.begin().await?;
    let Some(open) = open(&mut tx, owner).await? else {
        return Ok(None);
    };
    tx.commit().await?;
    Ok(Some(DocState { state: Bytes(open.doc.state()), head: open.head }))
}

/// What an editor that has edits up to `since` is missing: the edits after
/// it, or (if those have been folded away, or it's somehow ahead) the
/// whole document. `None` if there's no such owner.
pub async fn pull(db: &PgPool, owner: Owner, since: i64) -> sqlx::Result<Option<Pulled>> {
    // Twice at most: if there's no document yet, or text written some
    // other way to make into edits, `state` does that (it takes the lock),
    // and then it reads as usual.
    for _ in 0..2 {
        let Some(version) = owner.version(db).await? else {
            return Ok(None);
        };
        let stored = sqlx::query!("SELECT head, folded, version FROM docs WHERE owner = $1", owner.id())
            .fetch_optional(db)
            .await?;
        match stored {
            Some(stored) if stored.version == version && since >= stored.folded && since <= stored.head => {
                let edits = sqlx::query_scalar!(
                    "SELECT edit FROM doc_edits WHERE owner = $1 AND seq > $2 AND seq <= $3 ORDER BY seq",
                    owner.id(),
                    since,
                    stored.head,
                )
                .fetch_all(db)
                .await?;
                return Ok(Some(Pulled::Edits { edits: edits.into_iter().map(Bytes).collect(), head: stored.head }));
            }
            Some(stored) if stored.version == version => break,
            _ => {
                if state(db, owner).await?.is_none() {
                    return Ok(None);
                }
            }
        }
    }
    Ok(state(db, owner).await?.map(Pulled::Whole))
}

/// Takes in `by`'s edit: keeps it, and writes the owner's text as it now
/// reads. Sending one the server already has changes nothing, so an editor
/// can send again whatever it isn't sure arrived.
pub async fn push(db: &PgPool, owner: Owner, by: Uuid, edit: &[u8]) -> sqlx::Result<Push> {
    if edit.len() > MAX_UPDATE {
        return Ok(Push::Refused("that change is too big to send at once".into()));
    }
    let mut tx = db.begin().await?;
    let Some(mut open) = open(&mut tx, owner).await? else {
        return Ok(Push::Gone);
    };
    if !open.held.live {
        return Ok(Push::Gone);
    }
    // Deletions don't move what it's seen (`PageDoc::seen`): an edit that
    // only deletes changes just the text.
    let (seen, was) = (open.doc.seen(), open.doc.text());
    if let Err(err) = open.doc.apply(edit) {
        return Ok(Push::Refused(err.to_string()));
    }
    // An edit that builds on others it hasn't sent: it can't have come
    // from the document the server gave out.
    if open.doc.waiting() {
        return Ok(Push::Refused(format!("that change builds on others the {} doesn't have", owner.kind().noun())));
    }
    let text = open.doc.text();
    let mut updated_at = open.held.updated_at;
    if open.doc.seen() != seen || text != was {
        if let Err(why) = owner.kind().fits(&text) {
            return Ok(Push::Refused(why));
        }
        open.head += 1;
        add_edit(&mut tx, owner.id(), open.head, edit, Some(by)).await?;
        let (version, at) = owner.write(&mut tx, &text, by).await?;
        updated_at = at;
        sqlx::query!("UPDATE docs SET head = $2, version = $3 WHERE owner = $1", owner.id(), open.head, version)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Push::Kept(Pushed { updated_at }))
}

/// Folds the edits of documents that have run up more than `FOLD_AFTER`
/// into their snapshots, a batch at a time; how many it folded. Editors
/// further behind than that get the whole document next time they pull.
pub async fn fold(db: &PgPool) -> sqlx::Result<usize> {
    let due = sqlx::query!(
        r#"SELECT owner, kind AS "kind: Kind", scope FROM docs WHERE head - folded > $1 LIMIT $2"#,
        FOLD_AFTER,
        FOLD_BATCH,
    )
    .fetch_all(db)
    .await?;
    let mut folded = 0;
    for row in due {
        let mut tx = db.begin().await?;
        let Some(open) = open(&mut tx, Owner::from_row(row.kind, row.scope, row.owner)).await? else {
            continue;
        };
        if open.head > open.folded {
            sqlx::query!("UPDATE docs SET snapshot = $2, folded = $3 WHERE owner = $1", row.owner, open.doc.state(), open.head)
                .execute(&mut *tx)
                .await?;
            sqlx::query!("DELETE FROM doc_edits WHERE owner = $1 AND seq <= $2", row.owner, open.head)
                .execute(&mut *tx)
                .await?;
            folded += 1;
        }
        tx.commit().await?;
    }
    Ok(folded)
}
