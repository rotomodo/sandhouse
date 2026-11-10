//! LaTeX spaces' documents, their files and last compiles, and each
//! space's library of references (see `models::latex`). Callers check the
//! person is on the board and may do what they ask (`actions::latex`);
//! documents are found by board and id, so one board's can't be reached
//! through another's.
//!
//! A document is a space document (`db::space_docs`, `models::latex::LATEX`)
//! holding its title, main file and text files, which are edited together
//! through it (`api::docs`). Uploaded files (figures, fonts) are stored
//! objects beside it (`latex_uploads`), by path; a path is one or the
//! other. Changes to both go through the document's row lock (`lock`), so
//! they can't cross.
//!
//! A document in the trash (or whose space is) can't be changed; it can
//! still be opened, put back or deleted for good.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{
    PgConnection, PgPool, Postgres, Transaction,
    types::{Json, Uuid},
};

use super::{
    Affects,
    space_docs::{self, Changed, Open},
};
use models::{
    latex::{
        Build, BuildResult, LATEX, LatexDoc, LatexDocSummary, LatexFile, LatexProject, LatexRef, ProjectText,
        TrashedLatexDoc,
    },
    space_doc::{self, Kind, object_uuid},
    user::PublicUser,
};

fn decode(err: serde_json::Error) -> sqlx::Error {
    sqlx::Error::Decode(err.into())
}

fn project(value: Value) -> sqlx::Result<LatexProject> {
    serde_json::from_value(value).map_err(decode)
}

/// The documents in a LaTeX space, but those in the trash, in their order.
/// Empty if the space isn't one of the board's.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<LatexDocSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.updated_at,
                  d.size + (SELECT count(*) FROM latex_uploads f WHERE f.doc_id = d.id) AS "files!",
                  (SELECT b.result FROM latex_builds b WHERE b.doc_id = d.id) AS "built: Json<BuildResult>",
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM space_docs d
           LEFT JOIN users u ON u.id = d.updated_by
           WHERE d.board_id = $1 AND d.space_id = $2 AND d.kind = $3 AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        board,
        space,
        LATEX.name(),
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

/// A document's uploaded file.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub id: Uuid,
    pub path: String,
    pub key: String,
    pub size: i64,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
}

/// A document's uploaded files, by path.
pub async fn uploads(db: &PgPool, doc: Uuid) -> sqlx::Result<Vec<Upload>> {
    let rows = sqlx::query!(
        r#"SELECT f.id, f.path, f.object_key, f.data_size, f.updated_at,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM latex_uploads f LEFT JOIN users u ON u.id = f.updated_by
           WHERE f.doc_id = $1
           ORDER BY f.path"#,
        doc,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Upload {
            id: row.id,
            path: row.path,
            key: row.object_key,
            size: row.data_size,
            updated_at: row.updated_at,
            updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Document `id`'s project as it reads now, if it's a LaTeX document on
/// `board`, with the rest of what `space_docs::read` says.
async fn read_project(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<(LatexProject, space_docs::Read)>> {
    let Some(mut read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != LATEX.name() {
        return Ok(None);
    }
    let project = project(read.value.take())?;
    Ok(Some((project, read)))
}

/// A document with its files and last compile, in the trash or not
/// (`trashed_at` says; a document whose space is in the trash reads as in
/// the trash too).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<LatexDoc>> {
    let Some((project, read)) = read_project(db, board, id).await? else {
        return Ok(None);
    };
    let mut files: Vec<LatexFile> = project
        .files
        .iter()
        .map(|file| LatexFile {
            id: object_uuid(&file.id),
            path: file.path.clone(),
            text: true,
            size: file.body.len() as i64,
            updated_at: read.updated_at,
            updated_by: read.updated_by.clone(),
        })
        .collect();
    files.extend(uploads(db, id).await?.into_iter().map(|upload| LatexFile {
        id: upload.id,
        path: upload.path,
        text: false,
        size: upload.size,
        updated_at: upload.updated_at,
        updated_by: upload.updated_by,
    }));
    files.sort_by(|a, b| a.path.cmp(&b.path));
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
    let trashed_at = match (read.live, read.trashed_at) {
        (true, _) => None,
        (false, Some(at)) => Some(at),
        // In the trash with its space.
        (false, None) => {
            let at =
                sqlx::query_scalar!("SELECT trashed_at FROM spaces WHERE id = $1", read.space).fetch_one(db).await?;
            Some(at.unwrap_or(read.updated_at))
        }
    };
    Ok(Some(LatexDoc {
        id,
        board_id: board,
        space_id: read.space,
        title: project.title,
        main_file: project.main,
        files,
        build,
        updated_at: read.updated_at,
        trashed_at,
    }))
}

/// A document's files, by path, without what's in them. Empty if there's
/// no such document on the board.
pub async fn files(db: &PgPool, board: Uuid, doc: Uuid) -> sqlx::Result<Vec<LatexFile>> {
    Ok(find(db, board, doc).await?.map(|doc| doc.files).unwrap_or_default())
}

/// What's in a file, read.
#[derive(Clone, Debug, PartialEq)]
pub enum Contents {
    Text(String),
    Bytes(Vec<u8>),
}

/// What's in a file, as kept: text in the document, or anything else as
/// an object (`crate::files`), `size` bytes long.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    Text(String),
    Object { key: String, size: i64 },
}

/// A file of a document: its id, and its text, or the object its bytes
/// are. `None` if there's no such file in it, or no such document.
pub async fn read(db: &PgPool, board: Uuid, doc: Uuid, path: &str) -> sqlx::Result<Option<(Uuid, Stored)>> {
    let Some((project, _)) = read_project(db, board, doc).await? else {
        return Ok(None);
    };
    if let Some(file) = project.text(path) {
        return Ok(Some((object_uuid(&file.id), Stored::Text(file.body.clone()))));
    }
    let row =
        sqlx::query!("SELECT id, object_key, data_size FROM latex_uploads WHERE doc_id = $1 AND path = $2", doc, path)
            .fetch_optional(db)
            .await?;
    Ok(row.map(|row| (row.id, Stored::Object { key: row.object_key, size: row.data_size })))
}

/// Every file of a document, by path: what a compile sends. Empty if
/// there's no such document on the board.
pub async fn all_contents(db: &PgPool, board: Uuid, doc: Uuid) -> sqlx::Result<Vec<(String, Stored)>> {
    let Some((project, _)) = read_project(db, board, doc).await? else {
        return Ok(Vec::new());
    };
    let mut files: Vec<(String, Stored)> =
        project.files.into_iter().map(|file| (file.path, Stored::Text(file.body))).collect();
    files.extend(
        uploads(db, doc)
            .await?
            .into_iter()
            .map(|upload| (upload.path, Stored::Object { key: upload.key, size: upload.size })),
    );
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Marks the document changed by `by`: for changes to its uploads, which
/// aren't edits to it.
async fn touch(conn: &mut PgConnection, doc: Uuid, by: Uuid) -> sqlx::Result<()> {
    sqlx::query!("UPDATE space_docs SET updated_by = $2, updated_at = now() WHERE id = $1", doc, by)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Opens LaTeX document `doc` on `board` in `tx`, locking it, with its
/// project. `None` if there's no such document there, or it (or its
/// space) is in the trash.
async fn lock(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    doc: Uuid,
) -> sqlx::Result<Option<(Open, LatexProject)>> {
    let Some(open) = space_docs::open(tx, board, doc).await? else {
        return Ok(None);
    };
    if !open.live || open.kind.name() != LATEX.name() {
        return Ok(None);
    }
    let project = project(space_doc::read(&open.doc))?;
    Ok(Some((open, project)))
}

/// Makes `open`'s document hold `project`, as a change by `by` merged like
/// everyone's edits. `Err` with why if the document's rules refuse it.
async fn put(
    tx: &mut Transaction<'_, Postgres>,
    open: &mut Open,
    project: &LatexProject,
    by: Uuid,
) -> sqlx::Result<Result<(), String>> {
    let value = serde_json::to_value(project).map_err(decode)?;
    let changed = space_docs::change_open(tx, open, by, |current| {
        *current = value;
        Ok(())
    })
    .await?;
    Ok(match changed {
        Changed::Done(()) => Ok(()),
        Changed::Refused(why) => Err(why),
        Changed::Gone => Err("that document is gone".into()),
    })
}

/// The uploaded file at `path` in `doc`, if there's one.
async fn upload_at(conn: &mut PgConnection, doc: Uuid, path: &str) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT id FROM latex_uploads WHERE doc_id = $1 AND path = $2", doc, path)
        .fetch_optional(&mut *conn)
        .await
}

fn main_file(path: &str) -> String {
    format!("`{path}` is the main file; make another .tex file the main file first")
}

/// Writes a file whole: makes it if there's none at `path`, else replaces
/// what's in it (text over an upload or the other way round too; the
/// object it had goes). Returns its id. Callers check the path and size,
/// and keep an object's bytes first.
pub async fn write(
    db: &PgPool,
    board: Uuid,
    doc: Uuid,
    path: &str,
    contents: &Stored,
    by: Uuid,
) -> sqlx::Result<Changed<Uuid>> {
    let mut tx = db.begin().await?;
    let Some((mut open, mut project)) = lock(&mut tx, board, doc).await? else {
        return Ok(Changed::Gone);
    };
    let id = match contents {
        Stored::Text(text) => {
            let id = match project.files.iter_mut().find(|file| file.path == path) {
                Some(file) => {
                    file.body = text.clone();
                    object_uuid(&file.id)
                }
                None => {
                    let id = Uuid::new_v4();
                    project.files.push(ProjectText { id: id.to_string(), path: path.to_owned(), body: text.clone() });
                    id
                }
            };
            if let Err(why) = put(&mut tx, &mut open, &project, by).await? {
                return Ok(Changed::Refused(why));
            }
            sqlx::query!("DELETE FROM latex_uploads WHERE doc_id = $1 AND path = $2", doc, path)
                .execute(&mut *tx)
                .await?;
            id
        }
        Stored::Object { key, size } => {
            if let Some(at) = project.files.iter().position(|file| file.path == path) {
                if project.main == path {
                    return Ok(Changed::Refused(main_file(path)));
                }
                project.files.remove(at);
                if let Err(why) = put(&mut tx, &mut open, &project, by).await? {
                    return Ok(Changed::Refused(why));
                }
            }
            let id = sqlx::query_scalar!(
                "INSERT INTO latex_uploads (doc_id, path, object_key, data_size, updated_by) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (doc_id, path) DO UPDATE
                 SET object_key = EXCLUDED.object_key, data_size = EXCLUDED.data_size,
                     updated_by = EXCLUDED.updated_by, updated_at = now()
                 RETURNING id",
                doc,
                path,
                key,
                size,
                by,
            )
            .fetch_one(&mut *tx)
            .await?;
            touch(&mut tx, doc, by).await?;
            id
        }
    };
    tx.commit().await?;
    Ok(Changed::Done(id))
}

/// Moves (renames) a file to `to`, refused if there's no file at `from`,
/// or there's one at `to` already. The main file's new name goes with it.
pub async fn rename(db: &PgPool, board: Uuid, doc: Uuid, from: &str, to: &str, by: Uuid) -> sqlx::Result<Changed<()>> {
    let mut tx = db.begin().await?;
    let Some((mut open, mut project)) = lock(&mut tx, board, doc).await? else {
        return Ok(Changed::Gone);
    };
    if project.text(to).is_some() || upload_at(&mut tx, doc, to).await?.is_some() {
        return Ok(Changed::Refused(format!("there's a `{to}` already")));
    }
    if let Some(file) = project.files.iter_mut().find(|file| file.path == from) {
        file.path = to.to_owned();
        if project.main == from {
            project.main = to.to_owned();
        }
        if let Err(why) = put(&mut tx, &mut open, &project, by).await? {
            return Ok(Changed::Refused(why));
        }
    } else {
        let moved = sqlx::query!(
            "UPDATE latex_uploads SET path = $3, updated_by = $4, updated_at = now() WHERE doc_id = $1 AND path = $2",
            doc,
            from,
            to,
            by,
        )
        .one(&mut *tx)
        .await?;
        if !moved {
            return Ok(Changed::Refused(format!("there's no `{from}` in this document")));
        }
        touch(&mut tx, doc, by).await?;
    }
    tx.commit().await?;
    Ok(Changed::Done(()))
}

/// Removes a file: `Done(false)` if there's none at `path`. Not the main
/// file (refused).
pub async fn remove(db: &PgPool, board: Uuid, doc: Uuid, path: &str, by: Uuid) -> sqlx::Result<Changed<bool>> {
    let mut tx = db.begin().await?;
    let Some((mut open, mut project)) = lock(&mut tx, board, doc).await? else {
        return Ok(Changed::Gone);
    };
    if let Some(at) = project.files.iter().position(|file| file.path == path) {
        if project.main == path {
            return Ok(Changed::Refused(main_file(path)));
        }
        project.files.remove(at);
        if let Err(why) = put(&mut tx, &mut open, &project, by).await? {
            return Ok(Changed::Refused(why));
        }
    } else {
        let removed =
            sqlx::query!("DELETE FROM latex_uploads WHERE doc_id = $1 AND path = $2", doc, path).one(&mut *tx).await?;
        if !removed {
            return Ok(Changed::Done(false));
        }
        touch(&mut tx, doc, by).await?;
    }
    tx.commit().await?;
    Ok(Changed::Done(true))
}

/// Makes `path` (one of its text files) the file that's compiled:
/// `Done(false)` if there's no such text file in the document.
pub async fn set_main(db: &PgPool, board: Uuid, doc: Uuid, path: &str, by: Uuid) -> sqlx::Result<Changed<bool>> {
    space_docs::change(db, board, doc, &LATEX, by, |value| {
        let has = value["files"].as_array().is_some_and(|files| files.iter().any(|file| file["path"] == path));
        if has {
            value["main"] = Value::String(path.to_owned());
        }
        Ok(has)
    })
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
    Ok(sqlx::query_scalar!("SELECT pdf_key FROM latex_builds WHERE doc_id = $1", doc)
        .fetch_optional(db)
        .await?
        .flatten())
}

/// Moves a document to the trash. False if there's no such document, or
/// it's there already.
pub async fn trash(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    space_docs::trash(db, board, id, &LATEX, by).await
}

/// Takes a document out of the trash. False if there's no such document
/// there.
pub async fn restore(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    space_docs::restore(db, board, id, &LATEX).await
}

/// Deletes a document for good, with its uploads and last compile. Only
/// from the trash: false if there's no such document there.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    space_docs::delete(db, board, id, &LATEX).await
}

/// The documents in the board's trash, most recently trashed first. Not
/// those in a space that's in the trash, nor those in a space `viewer`
/// can't see.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedLatexDoc>> {
    let trashed = space_docs::trashed(db, board, &LATEX, viewer).await?;
    Ok(trashed
        .into_iter()
        .map(|doc| TrashedLatexDoc {
            id: doc.id,
            space_id: doc.space,
            space_title: doc.space_title,
            title: doc.title,
            trashed_at: doc.trashed_at,
            trashed_by: doc.trashed_by,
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
