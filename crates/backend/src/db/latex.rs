//! LaTeX spaces' documents, their files and last compiles, and each
//! space's library of references (see `models::latex`). Callers check the
//! person is on the board and may do what they ask (`actions::latex`);
//! documents are found by board and id, so one board's can't be reached
//! through another's.
//!
//! A document in the trash (or whose space is) can't be changed; it can
//! still be opened, put back or deleted for good. Text files are edited
//! together through `db::docs`; writing one whole here (`write_text`)
//! bumps its `version`, and the shared document makes the difference into
//! edits next time it's opened.

use sqlx::{PgPool, types::Json, types::Uuid};

use super::{Affects, trash::trash_ops};
use models::{
    latex::{Build, BuildResult, LatexDoc, LatexDocSummary, LatexFile, LatexRef, TrashedLatexDoc},
    user::PublicUser,
};

/// The documents in a LaTeX space, but those in the trash, in their order.
/// Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<LatexDocSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.updated_at,
                  (SELECT count(*) FROM latex_files f WHERE f.doc_id = d.id) AS "files!",
                  (SELECT b.result FROM latex_builds b WHERE b.doc_id = d.id) AS "built: Json<BuildResult>",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM latex_docs d
           LEFT JOIN users u ON u.id = d.updated_by
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        board,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| LatexDocSummary {
            id: row.id,
            space_id: row.space_id,
            title: row.title,
            files: row.files,
            updated_at: row.updated_at,
            updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            built: row.built.map(|built| built.0.status),
        })
        .collect())
}

/// Adds a document after the others in `space`, with `main.tex` holding
/// `starter`, and returns its id. `None` if the space isn't one of the
/// board's LaTeX spaces, or is in the trash. Already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    title: &str,
    starter: &str,
) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let Some(id) = sqlx::query_scalar!(
        "INSERT INTO latex_docs (board_id, space_id, title, created_by, updated_by, position)
         SELECT $1, $2, $3, $4, $4,
                (SELECT COALESCE(max(position), -1) + 1 FROM latex_docs WHERE space_id = $2)
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind = 'latex' AND trashed_at IS NULL)
         RETURNING id",
        board,
        space,
        title,
        by,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(None);
    };
    sqlx::query!(
        "INSERT INTO latex_files (doc_id, path, body, updated_by) VALUES ($1, 'main.tex', $2, $3)",
        id,
        starter,
        by,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(id))
}

/// A document with its files and last compile, in the trash or not
/// (`trashed_at` says; a document whose space is in the trash reads as in
/// the trash too).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<LatexDoc>> {
    let Some(row) = sqlx::query!(
        r#"SELECT d.id, d.board_id, d.space_id, d.title, d.main_file, d.updated_at,
                  COALESCE(d.trashed_at, s.trashed_at) AS trashed_at
           FROM latex_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let files = files(db, id).await?;
    let build = sqlx::query!(
        r#"SELECT b.result AS "result: Json<BuildResult>", b.pdf_key IS NOT NULL AS "has_pdf!", b.built_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM latex_builds b LEFT JOIN users u ON u.id = b.built_by
           WHERE b.doc_id = $1"#,
        id,
    )
    .fetch_optional(db)
    .await?
    .map(|row| {
        let result = row.result.0;
        Build {
            status: result.status,
            diagnostics: result.diagnostics,
            log: result.log,
            output: result.output,
            took_ms: result.took_ms,
            has_pdf: row.has_pdf,
            built_at: row.built_at,
            built_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        }
    });
    Ok(Some(LatexDoc {
        id: row.id,
        board_id: row.board_id,
        space_id: row.space_id,
        title: row.title,
        main_file: row.main_file,
        files,
        build,
        updated_at: row.updated_at,
        trashed_at: row.trashed_at,
    }))
}

/// A document's files, by path, without what's in them.
pub async fn files(db: &PgPool, doc: Uuid) -> sqlx::Result<Vec<LatexFile>> {
    let rows = sqlx::query!(
        r#"SELECT f.id, f.path, f.body IS NOT NULL AS "text!",
                  COALESCE(octet_length(f.body), f.data_size, 0)::bigint AS "size!", f.updated_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM latex_files f LEFT JOIN users u ON u.id = f.updated_by
           WHERE f.doc_id = $1
           ORDER BY f.path"#,
        doc,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| LatexFile {
            id: row.id,
            path: row.path,
            text: row.text,
            size: row.size,
            updated_at: row.updated_at,
            updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Whether a document and its space are out of the trash. False if there's
/// no such document on the board.
pub async fn live(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM latex_docs d JOIN spaces s ON s.id = d.space_id
                          WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL AND s.trashed_at IS NULL) AS "live!""#,
        board,
        id,
    )
    .fetch_one(db)
    .await
}

/// A file of a document: its id, and its text, or the object its bytes
/// are. `None` if there's no such file in it.
pub async fn read(db: &PgPool, doc: Uuid, path: &str) -> sqlx::Result<Option<(Uuid, Stored)>> {
    let row = sqlx::query!(
        "SELECT id, body, object_key, data_size FROM latex_files WHERE doc_id = $1 AND path = $2",
        doc,
        path,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.id, Stored::of(row.body, row.object_key, row.data_size))))
}

/// A file by id, if it's in `doc`: its path, and its text or object.
pub async fn read_id(db: &PgPool, doc: Uuid, file: Uuid) -> sqlx::Result<Option<(String, Stored)>> {
    let row = sqlx::query!(
        "SELECT path, body, object_key, data_size FROM latex_files WHERE doc_id = $1 AND id = $2",
        doc,
        file,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| (row.path, Stored::of(row.body, row.object_key, row.data_size))))
}

/// What's in a file, read.
#[derive(Clone, Debug, PartialEq)]
pub enum Contents {
    Text(String),
    Bytes(Vec<u8>),
}

/// What's in a file, as kept: text here, or anything else as an object
/// (`crate::files`), `size` bytes long.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    Text(String),
    Object { key: String, size: i64 },
}

impl Stored {
    fn of(body: Option<String>, object_key: Option<String>, size: Option<i64>) -> Stored {
        match (body, object_key) {
            (Some(body), _) => Stored::Text(body),
            // The table's check makes it one or the other.
            (None, key) => Stored::Object { key: key.unwrap_or_default(), size: size.unwrap_or_default() },
        }
    }
}

/// Every file of a document, by path: what a compile sends.
pub async fn all_contents(db: &PgPool, doc: Uuid) -> sqlx::Result<Vec<(String, Stored)>> {
    let rows = sqlx::query!(
        "SELECT path, body, object_key, data_size FROM latex_files WHERE doc_id = $1 ORDER BY path",
        doc,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.path, Stored::of(row.body, row.object_key, row.data_size))).collect())
}

/// How many bytes a document's files add up to, leaving out `except` (a
/// file about to be replaced).
pub async fn total_size(db: &PgPool, doc: Uuid, except: Option<&str>) -> sqlx::Result<i64> {
    sqlx::query_scalar!(
        r#"SELECT COALESCE(sum(COALESCE(octet_length(body), data_size, 0)), 0)::bigint AS "size!"
           FROM latex_files WHERE doc_id = $1 AND path IS DISTINCT FROM $2"#,
        doc,
        except,
    )
    .fetch_one(db)
    .await
}

/// How many files a document has.
pub async fn file_count(db: &PgPool, doc: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM latex_files WHERE doc_id = $1"#, doc).fetch_one(db).await
}

/// Writes a file whole: makes it if there's none at `path`, else replaces
/// what's in it (text over an object or the other way round too; the
/// object it had goes). Returns its id. Callers check the document is live
/// and the path and size, and keep an object's bytes first.
pub async fn write(db: &PgPool, doc: Uuid, path: &str, contents: &Stored, by: Uuid) -> sqlx::Result<Uuid> {
    let (body, object_key, size) = match contents {
        Stored::Text(text) => (Some(text.as_str()), None, None),
        Stored::Object { key, size } => (None, Some(key.as_str()), Some(*size)),
    };
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO latex_files (doc_id, path, body, object_key, data_size, updated_by) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (doc_id, path) DO UPDATE
         SET body = EXCLUDED.body, object_key = EXCLUDED.object_key, data_size = EXCLUDED.data_size,
             updated_by = EXCLUDED.updated_by
         RETURNING id",
        doc,
        path,
        body,
        object_key,
        size,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    touch(&mut tx, doc, by).await?;
    tx.commit().await?;
    Ok(id)
}

/// Marks the document changed by `by`.
pub(crate) async fn touch(tx: &mut sqlx::PgConnection, doc: Uuid, by: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE latex_docs SET updated_by = $2, updated_at = now() WHERE id = $1", doc, by)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Moves (renames) a file to `to`. False if there's no file at `from`, or
/// there's one at `to` already. The main file's new name goes with it.
pub async fn rename(db: &PgPool, doc: Uuid, from: &str, to: &str, by: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let moved = sqlx::query!(
        "UPDATE latex_files SET path = $3, updated_by = $4
         WHERE doc_id = $1 AND path = $2
           AND NOT EXISTS (SELECT 1 FROM latex_files WHERE doc_id = $1 AND path = $3)",
        doc,
        from,
        to,
        by,
    )
    .one(&mut *tx)
    .await?;
    if moved {
        sqlx::query!("UPDATE latex_docs SET main_file = $3 WHERE id = $1 AND main_file = $2", doc, from, to)
            .execute(&mut *tx)
            .await?;
        touch(&mut tx, doc, by).await?;
    }
    tx.commit().await?;
    Ok(moved)
}

/// Removes a file. False if there's none at `path`.
pub async fn remove(db: &PgPool, doc: Uuid, path: &str, by: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let removed =
        sqlx::query!("DELETE FROM latex_files WHERE doc_id = $1 AND path = $2", doc, path).one(&mut *tx).await?;
    if removed {
        touch(&mut tx, doc, by).await?;
    }
    tx.commit().await?;
    Ok(removed)
}

/// A new title. False if there's no such document, or it (or its space)
/// is in the trash. Already validated.
pub async fn rename_doc(db: &PgPool, board: Uuid, id: Uuid, title: &str, by: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE latex_docs d SET title = $3, updated_by = $4
         WHERE d.board_id = $1 AND d.id = $2 AND d.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = d.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
        by,
    )
    .one(db)
    .await
}

/// Makes `path` (one of its .tex files) the file that's compiled. False if
/// there's no such file in the document.
pub async fn set_main(db: &PgPool, doc: Uuid, path: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE latex_docs SET main_file = $2
         WHERE id = $1 AND EXISTS (SELECT 1 FROM latex_files WHERE doc_id = $1 AND path = $2 AND body IS NOT NULL)",
        doc,
        path,
    )
    .one(db)
    .await
}

/// Keeps a compile's outcome (and its PDF, if it made one, already kept
/// as the object `pdf_key`) as the document's last; the last one's PDF
/// goes.
pub async fn save_build(
    db: &PgPool,
    doc: Uuid,
    pdf_key: Option<&str>,
    result: &BuildResult,
    by: Uuid,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO latex_builds (doc_id, pdf_key, result, built_by, built_at) VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (doc_id) DO UPDATE
         SET pdf_key = EXCLUDED.pdf_key, result = EXCLUDED.result, built_by = EXCLUDED.built_by, built_at = now()",
        doc,
        pdf_key,
        Json(result) as _,
        by,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The object the last compile's PDF is, if it made one.
pub async fn pdf(db: &PgPool, doc: Uuid) -> sqlx::Result<Option<String>> {
    Ok(sqlx::query_scalar!("SELECT pdf_key FROM latex_builds WHERE doc_id = $1", doc).fetch_optional(db).await?.flatten())
}

trash_ops! { "latex_docs", "id": Uuid;
    /// Moves a document to the trash. False if there's no such document, or
    /// it's there already.
    trash => pub trash;
    /// Takes a document out of the trash. False if there's no such
    /// document there.
    restore => pub restore;
    /// Deletes a document for good, with its files. Only from the trash:
    /// false if there's no such document there.
    delete => pub delete;
}

/// The documents in the board's trash, most recently trashed first. Not
/// those in a space that's in the trash, nor those in a space `viewer`
/// can't see.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedLatexDoc>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, s.title AS space_title, d.title, d.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM latex_docs d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN users u ON u.id = d.trashed_by
           WHERE d.board_id = $1 AND d.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY d.trashed_at DESC, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedLatexDoc {
            id: row.id,
            space_id: row.space_id,
            space_title: row.space_title,
            title: row.title,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// A space's library, by key.
pub async fn refs(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<LatexRef>> {
    sqlx::query_as!(
        LatexRef,
        "SELECT id, key, entry, title, authors, year, doi FROM latex_refs
         WHERE board_id = $1 AND space_id = $2 ORDER BY lower(key), id",
        board,
        space,
    )
    .fetch_all(db)
    .await
}

/// How many references a space's library has.
pub async fn ref_count(db: &PgPool, space: Uuid) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM latex_refs WHERE space_id = $1"#, space).fetch_one(db).await
}

/// Whether the space's library has a reference with `key`.
pub async fn has_key(db: &PgPool, space: Uuid, key: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM latex_refs WHERE space_id = $1 AND key = $2) AS "has!""#,
        space,
        key
    )
    .fetch_one(db)
    .await
}

/// Adds a reference to a space's library, or with a key it has already,
/// replaces that one. Already validated.
pub async fn put_ref(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, found: &LatexRef) -> sqlx::Result<LatexRef> {
    sqlx::query_as!(
        LatexRef,
        "INSERT INTO latex_refs (board_id, space_id, key, entry, title, authors, year, doi, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (space_id, key) DO UPDATE
         SET entry = EXCLUDED.entry, title = EXCLUDED.title, authors = EXCLUDED.authors,
             year = EXCLUDED.year, doi = EXCLUDED.doi
         RETURNING id, key, entry, title, authors, year, doi",
        board,
        space,
        found.key,
        found.entry,
        found.title,
        found.authors,
        found.year,
        found.doi,
        by,
    )
    .fetch_one(db)
    .await
}

/// Takes a reference out of a space's library. False if there's no such
/// reference in it.
pub async fn remove_ref(db: &PgPool, board: Uuid, space: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!("DELETE FROM latex_refs WHERE board_id = $1 AND space_id = $2 AND id = $3", board, space, id)
        .one(db)
        .await
}
