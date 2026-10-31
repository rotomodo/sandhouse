//! Pages' bodies as shared documents (`models::collab`): each page's edits
//! kept in order after a snapshot (`page_docs`, `page_edits`), taken in
//! from editors (`push`), handed out to them (`state`, `pull`), and folded
//! into the snapshot now and then (`fold`).
//!
//! `board_pages.body` stays the text everything else reads. Each edit that
//! lands writes it, with a revision, in the same transaction. Anything that
//! writes the body some other way (`pages::save_over`, restoring a
//! revision, an older app's `save`) moves the page's `version` on past
//! the one the document last matched; the next time anyone opens or pulls
//! the page (`open`), the difference is made into an edit by the server,
//! so it merges with everyone's typing instead of replacing it.
//!
//! Every write goes through `open`, which locks the page's row first, so
//! the edits, the document and the body always move together.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use models::{
    collab::{Bytes, DocState, MAX_UPDATE, PageDoc, Pulled, Pushed},
    page::Page,
};

/// How many edits a page's log runs to past its snapshot before `fold`
/// puts them in it.
pub const FOLD_AFTER: i64 = 200;
/// How many pages one `fold` does at most.
const FOLD_BATCH: i64 = 100;

/// What became of an edit.
#[derive(Debug)]
pub enum Push {
    Kept(Pushed),
    /// No such page on the board, or it (or its space) is in the trash.
    Gone,
    /// Not taken, for this reason: not an edit of this page, or it would
    /// make the page too long. The editor starts over from the server's.
    Refused(String),
}

/// A page's document, open in a transaction that holds its row.
struct Open {
    doc: PageDoc,
    head: i64,
    folded: i64,
}

/// A stored document that doesn't read back, which shouldn't happen.
fn corrupt(err: models::collab::BadUpdate) -> sqlx::Error {
    sqlx::Error::Decode(err.to_string().into())
}

/// Opens `page`'s document in `tx`, locking the page: made from its body
/// if it hasn't one yet, and with a body written some other way since made
/// into an edit. `None` if there's no such page on `board`; `live` says
/// whether it and its space are out of the trash.
async fn open(tx: &mut Transaction<'_, Postgres>, board: Uuid, page: Uuid) -> sqlx::Result<Option<(Open, bool)>> {
    let Some(row) = sqlx::query!(
        r#"SELECT p.body, p.version, p.updated_by, (p.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!"
           FROM board_pages p JOIN spaces s ON s.id = p.space_id
           WHERE p.board_id = $1 AND p.id = $2
           FOR UPDATE OF p"#,
        board,
        page,
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    let stored = sqlx::query!("SELECT snapshot, folded, head, version FROM page_docs WHERE page_id = $1 FOR UPDATE", page)
        .fetch_optional(&mut **tx)
        .await?;
    let Some(stored) = stored else {
        // Its first: the body as it is, made by the server alone (see
        // `PageDoc::from_text`).
        let doc = PageDoc::from_text(&row.body);
        sqlx::query!(
            "INSERT INTO page_docs (page_id, snapshot, version) VALUES ($1, $2, $3)",
            page,
            doc.state(),
            row.version,
        )
        .execute(&mut **tx)
        .await?;
        return Ok(Some((Open { doc, head: 0, folded: 0 }, row.live)));
    };
    let mut doc = PageDoc::from_state(&stored.snapshot).map_err(corrupt)?;
    let edits = sqlx::query_scalar!("SELECT edit FROM page_edits WHERE page_id = $1 AND seq > $2 ORDER BY seq", page, stored.folded)
        .fetch_all(&mut **tx)
        .await?;
    for edit in &edits {
        doc.apply(edit).map_err(corrupt)?;
    }
    let mut open = Open { doc, head: stored.head, folded: stored.folded };
    if stored.version != row.version {
        // Written some other way since: the difference, as an edit.
        if let Some(edit) = open.doc.edit_to(&row.body) {
            open.head += 1;
            add_edit(tx, page, open.head, &edit, row.updated_by).await?;
        }
        sqlx::query!("UPDATE page_docs SET head = $2, version = $3 WHERE page_id = $1", page, open.head, row.version)
            .execute(&mut **tx)
            .await?;
    }
    Ok(Some((open, row.live)))
}

async fn add_edit(tx: &mut Transaction<'_, Postgres>, page: Uuid, seq: i64, edit: &[u8], by: Option<Uuid>) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO page_edits (page_id, seq, edit, by_user) VALUES ($1, $2, $3, $4)", page, seq, edit, by)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// The page's whole document, for an editor opening it. `None` if there's
/// no such page on the board.
pub async fn state(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Option<DocState>> {
    let mut tx = db.begin().await?;
    let Some((open, _)) = open(&mut tx, board, page).await? else {
        return Ok(None);
    };
    tx.commit().await?;
    Ok(Some(DocState { state: Bytes(open.doc.state()), head: open.head }))
}

/// What an editor that has edits up to `since` is missing: the edits after
/// it, or (if those have been folded away, or it's somehow ahead) the
/// whole document. `None` if there's no such page on the board.
pub async fn pull(db: &PgPool, board: Uuid, page: Uuid, since: i64) -> sqlx::Result<Option<Pulled>> {
    // Twice at most: if there's no document yet, or a body written some
    // other way to make into edits, `state` does that (it takes the lock),
    // and then it reads as usual.
    for _ in 0..2 {
        let row = sqlx::query!(
            r#"SELECT d.head AS "head?", d.folded AS "folded?", (d.version IS NOT DISTINCT FROM p.version) AS "matches!"
               FROM board_pages p LEFT JOIN page_docs d ON d.page_id = p.id
               WHERE p.board_id = $1 AND p.id = $2"#,
            board,
            page,
        )
        .fetch_optional(db)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        match (row.head, row.folded, row.matches) {
            (Some(head), Some(folded), true) if since >= folded && since <= head => {
                return Ok(Some(edits_after(db, page, since, head).await?));
            }
            (Some(_), Some(_), true) => break,
            _ => {
                if state(db, board, page).await?.is_none() {
                    return Ok(None);
                }
            }
        }
    }
    Ok(state(db, board, page).await?.map(Pulled::Whole))
}

async fn edits_after(db: &PgPool, page: Uuid, since: i64, head: i64) -> sqlx::Result<Pulled> {
    let edits = sqlx::query_scalar!(
        "SELECT edit FROM page_edits WHERE page_id = $1 AND seq > $2 AND seq <= $3 ORDER BY seq",
        page,
        since,
        head,
    )
    .fetch_all(db)
    .await?;
    Ok(Pulled::Edits { edits: edits.into_iter().map(Bytes).collect(), head })
}

/// Takes in `by`'s edit to the page: keeps it, and writes the body (and a
/// revision) as it now reads. Sending one the server already has changes
/// nothing, so an editor can send again whatever it isn't sure arrived.
pub async fn push(db: &PgPool, board: Uuid, page: Uuid, by: Uuid, edit: &[u8]) -> sqlx::Result<Push> {
    if edit.len() > MAX_UPDATE {
        return Ok(Push::Refused("that change is too big to send at once".into()));
    }
    let mut tx = db.begin().await?;
    let Some((mut open, live)) = open(&mut tx, board, page).await? else {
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
    // An edit that builds on others it hasn't sent: it can't have come
    // from the document the server gave out.
    if open.doc.waiting() {
        return Ok(Push::Refused("that change builds on others the page doesn't have".into()));
    }
    let body = open.doc.text();
    if open.doc.seen() != seen || body != was {
        if body.chars().count() > Page::MAX_BODY {
            return Ok(Push::Refused(format!("pages are at most {} characters", Page::MAX_BODY)));
        }
        open.head += 1;
        add_edit(&mut tx, page, open.head, edit, Some(by)).await?;
        let version = sqlx::query_scalar!(
            "UPDATE board_pages SET body = $2, updated_by = $3 WHERE id = $1 RETURNING version",
            page,
            body,
            by,
        )
        .fetch_one(&mut *tx)
        .await?;
        super::pages::record(&mut tx, page, by, true).await?;
        sqlx::query!("UPDATE page_docs SET head = $2, version = $3 WHERE page_id = $1", page, open.head, version)
            .execute(&mut *tx)
            .await?;
    }
    let updated_at = sqlx::query_scalar!("SELECT updated_at FROM board_pages WHERE id = $1", page).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Push::Kept(Pushed { updated_at }))
}

/// Folds the edits of pages that have run up more than `FOLD_AFTER` into
/// their snapshots, a batch at a time; how many pages it folded. Editors
/// further behind than that get the whole document next time they pull.
pub async fn fold(db: &PgPool) -> sqlx::Result<usize> {
    let pages = sqlx::query!(
        "SELECT d.page_id, p.board_id FROM page_docs d JOIN board_pages p ON p.id = d.page_id
         WHERE d.head - d.folded > $1 LIMIT $2",
        FOLD_AFTER,
        FOLD_BATCH,
    )
    .fetch_all(db)
    .await?;
    let mut folded = 0;
    for row in pages {
        let mut tx = db.begin().await?;
        let Some((open, _)) = open(&mut tx, row.board_id, row.page_id).await? else {
            continue;
        };
        if open.head > open.folded {
            sqlx::query!("UPDATE page_docs SET snapshot = $2, folded = $3 WHERE page_id = $1", row.page_id, open.doc.state(), open.head)
                .execute(&mut *tx)
                .await?;
            sqlx::query!("DELETE FROM page_edits WHERE page_id = $1 AND seq <= $2", row.page_id, open.head)
                .execute(&mut *tx)
                .await?;
            folded += 1;
        }
        tx.commit().await?;
    }
    Ok(folded)
}
