//! LaTeX documents' text files as shared documents (`models::collab`), as
//! `db::page_docs` does for pages: each file's edits kept in order after a
//! snapshot (`latex_file_docs`, `latex_file_edits`), taken in from editors
//! (`push`), handed out (`state`, `pull`), and folded into the snapshot
//! now and then (`fold`).
//!
//! `latex_files.body` stays the text compiles and everything else read.
//! Each edit that lands writes it in the same transaction. A body written
//! some other way (`db::latex::write`: an assistant, an upload) moves the
//! file's `version` past the one the document last matched, and the next
//! time anyone opens or pulls it the difference is made into an edit, so
//! it merges with everyone's typing. Only the server makes a document from
//! text (`PageDoc::from_text`), so the text is never put in twice.
//!
//! Every write goes through `open`, which locks the file's row first.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use models::{
    collab::{Bytes, DocState, MAX_UPDATE, PageDoc, Pulled, Pushed},
    latex::MAX_TEXT_FILE,
};

/// How many edits a file's log runs to past its snapshot before `fold`
/// puts them in it.
pub const FOLD_AFTER: i64 = 200;
const FOLD_BATCH: i64 = 100;

/// What became of an edit.
#[derive(Debug)]
pub enum Push {
    Kept(Pushed),
    /// No such text file in the document, or the document (or its space)
    /// is in the trash.
    Gone,
    /// Not taken, for this reason. The editor starts over from the server's.
    Refused(String),
}

struct Open {
    doc: PageDoc,
    head: i64,
    folded: i64,
}

fn corrupt(err: models::collab::BadUpdate) -> sqlx::Error {
    sqlx::Error::Decode(err.to_string().into())
}

/// Opens text file `file` of document `doc` in `tx`, locking it: made from
/// its body if it hasn't a shared document yet, and with a body written
/// some other way since made into an edit. `None` if there's no such text
/// file in the document; `live` says whether the document and its space
/// are out of the trash.
async fn open(tx: &mut Transaction<'_, Postgres>, doc: Uuid, file: Uuid) -> sqlx::Result<Option<(Open, bool)>> {
    let Some(row) = sqlx::query!(
        r#"SELECT f.body AS "body!", f.version, f.updated_by,
                  (d.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
           FROM latex_files f JOIN latex_docs d ON d.id = f.doc_id JOIN spaces s ON s.id = d.space_id
           WHERE f.doc_id = $1 AND f.id = $2 AND f.body IS NOT NULL
           FOR UPDATE OF f"#,
        doc,
        file,
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    let stored =
        sqlx::query!("SELECT snapshot, folded, head, version FROM latex_file_docs WHERE file_id = $1 FOR UPDATE", file)
            .fetch_optional(&mut **tx)
            .await?;
    let Some(stored) = stored else {
        let made = PageDoc::from_text(&row.body);
        sqlx::query!(
            "INSERT INTO latex_file_docs (file_id, snapshot, version) VALUES ($1, $2, $3)",
            file,
            made.state(),
            row.version,
        )
        .execute(&mut **tx)
        .await?;
        return Ok(Some((Open { doc: made, head: 0, folded: 0 }, row.live)));
    };
    let mut shared = PageDoc::from_state(&stored.snapshot).map_err(corrupt)?;
    let edits = sqlx::query_scalar!(
        "SELECT edit FROM latex_file_edits WHERE file_id = $1 AND seq > $2 ORDER BY seq",
        file,
        stored.folded
    )
    .fetch_all(&mut **tx)
    .await?;
    for edit in &edits {
        shared.apply(edit).map_err(corrupt)?;
    }
    let mut open = Open { doc: shared, head: stored.head, folded: stored.folded };
    if stored.version != row.version {
        if let Some(edit) = open.doc.edit_to(&row.body) {
            open.head += 1;
            add_edit(tx, file, open.head, &edit, row.updated_by).await?;
        }
        sqlx::query!(
            "UPDATE latex_file_docs SET head = $2, version = $3 WHERE file_id = $1",
            file,
            open.head,
            row.version
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(Some((open, row.live)))
}

async fn add_edit(
    tx: &mut Transaction<'_, Postgres>,
    file: Uuid,
    seq: i64,
    edit: &[u8],
    by: Option<Uuid>,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO latex_file_edits (file_id, seq, edit, by_user) VALUES ($1, $2, $3, $4)",
        file,
        seq,
        edit,
        by
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The file's whole shared document, for an editor opening it. `None` if
/// there's no such text file in the document.
pub async fn state(db: &PgPool, doc: Uuid, file: Uuid) -> sqlx::Result<Option<DocState>> {
    let mut tx = db.begin().await?;
    let Some((open, _)) = open(&mut tx, doc, file).await? else {
        return Ok(None);
    };
    tx.commit().await?;
    Ok(Some(DocState { state: Bytes(open.doc.state()), head: open.head }))
}

/// What an editor with edits up to `since` is missing: the edits after it,
/// or the whole document if those have been folded away. `None` if there's
/// no such text file.
pub async fn pull(db: &PgPool, doc: Uuid, file: Uuid, since: i64) -> sqlx::Result<Option<Pulled>> {
    for _ in 0..2 {
        let row = sqlx::query!(
            r#"SELECT d.head AS "head?", d.folded AS "folded?", (d.version IS NOT DISTINCT FROM f.version) AS "matches!"
               FROM latex_files f LEFT JOIN latex_file_docs d ON d.file_id = f.id
               WHERE f.doc_id = $1 AND f.id = $2 AND f.body IS NOT NULL"#,
            doc,
            file,
        )
        .fetch_optional(db)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        match (row.head, row.folded, row.matches) {
            (Some(head), Some(folded), true) if since >= folded && since <= head => {
                let edits = sqlx::query_scalar!(
                    "SELECT edit FROM latex_file_edits WHERE file_id = $1 AND seq > $2 AND seq <= $3 ORDER BY seq",
                    file,
                    since,
                    head,
                )
                .fetch_all(db)
                .await?;
                return Ok(Some(Pulled::Edits { edits: edits.into_iter().map(Bytes).collect(), head }));
            }
            (Some(_), Some(_), true) => break,
            _ => {
                if state(db, doc, file).await?.is_none() {
                    return Ok(None);
                }
            }
        }
    }
    Ok(state(db, doc, file).await?.map(Pulled::Whole))
}

/// Takes in `by`'s edit to the file: keeps it, and writes the body as it
/// now reads. Sending one the server already has changes nothing.
pub async fn push(db: &PgPool, doc: Uuid, file: Uuid, by: Uuid, edit: &[u8]) -> sqlx::Result<Push> {
    if edit.len() > MAX_UPDATE {
        return Ok(Push::Refused("that change is too big to send at once".into()));
    }
    let mut tx = db.begin().await?;
    let Some((mut open, live)) = open(&mut tx, doc, file).await? else {
        return Ok(Push::Gone);
    };
    if !live {
        return Ok(Push::Gone);
    }
    // Deletions don't move what it's seen (`PageDoc::seen`): an edit that
    // only deletes changes just the text.
    let (seen, was) = (open.doc.seen(), open.doc.text());
    if let Err(err) = open.doc.apply(edit) {
        return Ok(Push::Refused(err.to_string()));
    }
    if open.doc.waiting() {
        return Ok(Push::Refused("that change builds on others the file doesn't have".into()));
    }
    let body = open.doc.text();
    if open.doc.seen() != seen || body != was {
        if body.len() > MAX_TEXT_FILE {
            return Ok(Push::Refused(format!("a file can be at most {} MB", MAX_TEXT_FILE / 1024 / 1024)));
        }
        open.head += 1;
        add_edit(&mut tx, file, open.head, edit, Some(by)).await?;
        let version = sqlx::query_scalar!(
            "UPDATE latex_files SET body = $2, updated_by = $3 WHERE id = $1 RETURNING version",
            file,
            body,
            by
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!("UPDATE latex_file_docs SET head = $2, version = $3 WHERE file_id = $1", file, open.head, version)
            .execute(&mut *tx)
            .await?;
        super::latex::touch(&mut tx, doc, by).await?;
    }
    let updated_at =
        sqlx::query_scalar!("SELECT updated_at FROM latex_files WHERE id = $1", file).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Push::Kept(Pushed { updated_at }))
}

/// Folds the edits of files that have run up more than `FOLD_AFTER` into
/// their snapshots, a batch at a time; how many it folded.
pub async fn fold(db: &PgPool) -> sqlx::Result<usize> {
    let files = sqlx::query!(
        "SELECT d.file_id, f.doc_id FROM latex_file_docs d JOIN latex_files f ON f.id = d.file_id
         WHERE d.head - d.folded > $1 LIMIT $2",
        FOLD_AFTER,
        FOLD_BATCH,
    )
    .fetch_all(db)
    .await?;
    let mut folded = 0;
    for row in files {
        let mut tx = db.begin().await?;
        let Some((open, _)) = open(&mut tx, row.doc_id, row.file_id).await? else {
            continue;
        };
        if open.head > open.folded {
            sqlx::query!(
                "UPDATE latex_file_docs SET snapshot = $2, folded = $3 WHERE file_id = $1",
                row.file_id,
                open.doc.state(),
                open.head
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!("DELETE FROM latex_file_edits WHERE file_id = $1 AND seq <= $2", row.file_id, open.head)
                .execute(&mut *tx)
                .await?;
            folded += 1;
        }
        tx.commit().await?;
    }
    Ok(folded)
}
