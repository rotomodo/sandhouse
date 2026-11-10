//! Pages and LaTeX documents, from their tables (`board_pages`,
//! `page_revisions`, `latex_docs`, `latex_files`) to space documents
//! (20261209000001_page_latex_documents.sql). They keep their ids, so
//! links to them still work, and so do LaTeX files' (in the document).
//!
//! A page's revisions are written into its document one after another, by
//! whoever made each, so its history (`space_doc_versions`) reads as it
//! did. Permissions are per space now: a page limited to fewer people than
//! its space moves, with the pages under it, to a space of its own that
//! has that limit (`limited_space`), so nobody sees more than before.

use std::collections::HashMap;

use anyhow::{anyhow, ensure};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction, types::Uuid};

use super::study::{Row, create};
use crate::db::space_docs::{self, Place};
use models::{
    latex::LATEX,
    page::{PAGE, PageLimit},
    space_doc::{self, Kind},
};

/// Whether a page or LaTeX document hasn't moved yet.
pub(super) async fn needed(db: &mut sqlx::PgConnection) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM board_pages p WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id))
               OR EXISTS (SELECT 1 FROM latex_docs l WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = l.id))
               AS "needed!""#
    )
    .fetch_one(db)
    .await
}

pub(super) async fn run(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<String> {
    let (pages, versions, spaces) = pages(tx).await?;
    let (docs, files) = latex(tx).await?;
    check(tx).await?;
    Ok(format!(
        "{pages} pages ({versions} versions), {spaces} spaces for limited pages, {docs} LaTeX documents ({files} files)"
    ))
}

struct OldPage {
    id: Uuid,
    board_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    title: String,
    body: String,
    emoji: Option<String>,
    is_template: bool,
    position: i32,
    limit_level: Option<PageLimit>,
    private_to: Option<Uuid>,
    created_by: Option<Uuid>,
    updated_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    trashed_at: Option<DateTime<Utc>>,
    trashed_by: Option<Uuid>,
}

/// Pages not moved yet: how many, how many versions they came with, and
/// how many spaces were made for limited ones.
async fn pages(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<(usize, usize, usize)> {
    // Parents before their children, so each has its parent to sit under.
    let pages = sqlx::query_as!(
        OldPage,
        r#"WITH RECURSIVE tree AS (
               SELECT id, 0 AS depth FROM board_pages WHERE parent_id IS NULL
               UNION ALL
               SELECT p.id, t.depth + 1 FROM board_pages p JOIN tree t ON p.parent_id = t.id
           )
           SELECT p.id, p.board_id, p.space_id, p.parent_id, p.title, p.body, p.emoji, p.is_template, p.position,
                  p.limit_level AS "limit_level: PageLimit", p.private_to, p.created_by, p.updated_by,
                  p.created_at, p.updated_at, p.trashed_at, p.trashed_by
           FROM board_pages p JOIN tree t ON t.id = p.id
           WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = p.id)
           ORDER BY t.depth, p.position, p.created_at, p.id"#
    )
    .fetch_all(&mut **tx)
    .await?;
    // Which space each page goes to: its own, or (for a limited page and
    // everything under it) one made with its limit.
    let mut space_of: HashMap<Uuid, Uuid> = HashMap::new();
    let mut made: HashMap<(Uuid, String), Uuid> = HashMap::new();
    let mut versions = 0;
    for page in &pages {
        let inherited = page.parent_id.and_then(|parent| space_of.get(&parent).copied());
        let (space, parent) = match (page.limit_level, inherited) {
            (Some(limit), _) => match limited_space(tx, page, limit, &mut made).await? {
                // At the top of its new space.
                Some(space) => (space, None),
                None => (inherited.unwrap_or(page.space_id), page.parent_id),
            },
            (None, Some(space)) => (space, page.parent_id),
            (None, None) => (page.space_id, page.parent_id),
        };
        space_of.insert(page.id, space);
        versions += move_page(tx, page, space, parent).await?;
    }
    Ok((pages.len(), versions, made.len()))
}

/// The space a page limited to `limit` moves to, made the first time it's
/// needed: beside its own, seen by those the limit lets see it. `None`
/// when the limit narrows nothing (a board-only page in a space that
/// isn't public).
async fn limited_space(
    tx: &mut Transaction<'_, Postgres>,
    page: &OldPage,
    limit: PageLimit,
    made: &mut HashMap<(Uuid, String), Uuid>,
) -> anyhow::Result<Option<Uuid>> {
    let space = sqlx::query!(
        r#"SELECT kind::text AS "kind!", title, emoji, is_public, private_to, members_only, created_by
           FROM spaces WHERE id = $1"#,
        page.space_id,
    )
    .fetch_one(&mut **tx)
    .await?;
    let mut members: Vec<Uuid> = Vec::new();
    let (key, suffix, private_to, members_only) = match limit {
        PageLimit::Board if !space.is_public => return Ok(None),
        PageLimit::Board => ("board".to_owned(), "board only", space.private_to, space.members_only),
        PageLimit::Private => {
            let who =
                page.private_to.or(page.created_by).ok_or_else(|| anyhow!("private page {} has nobody", page.id))?;
            (format!("private {who}"), "private", Some(who), false)
        }
        PageLimit::Members => {
            members = sqlx::query_scalar!("SELECT user_id FROM page_members WHERE page_id = $1", page.id)
                .fetch_all(&mut **tx)
                .await?;
            members.extend(page.created_by);
            members.sort();
            members.dedup();
            (format!("members {members:?}"), "chosen people", None, true)
        }
    };
    if let Some(space) = made.get(&(page.space_id, key.clone())) {
        return Ok(Some(*space));
    }
    let base: String = space.title.chars().take(80 - suffix.len() - 3).collect();
    let title = format!("{} ({suffix})", base.trim_end());
    let id = sqlx::query_scalar!(
        "INSERT INTO spaces (board_id, kind, title, emoji, is_public, private_to, members_only, created_by, position)
         VALUES ($1, $2::text::space_kind, $3, $4, false, $5, $6, $7,
                 (SELECT COALESCE(max(position), -1) + 1 FROM spaces WHERE board_id = $1))
         RETURNING id",
        page.board_id,
        space.kind,
        title,
        space.emoji,
        private_to,
        members_only,
        space.created_by,
    )
    .fetch_one(&mut **tx)
    .await?;
    for member in &members {
        sqlx::query!("INSERT INTO space_members (space_id, user_id) VALUES ($1, $2)", id, member)
            .execute(&mut **tx)
            .await?;
    }
    // A board-only space has the same members as the one it's beside.
    if limit == PageLimit::Board && space.members_only {
        sqlx::query!(
            "INSERT INTO space_members (space_id, user_id) SELECT $1, user_id FROM space_members WHERE space_id = $2",
            id,
            page.space_id,
        )
        .execute(&mut **tx)
        .await?;
    }
    made.insert((page.space_id, key), id);
    Ok(Some(id))
}

/// Makes `page`'s document in `space` under `parent`, its revisions
/// written in one by one; how many versions it has.
async fn move_page(
    tx: &mut Transaction<'_, Postgres>,
    page: &OldPage,
    space: Uuid,
    parent: Option<Uuid>,
) -> anyhow::Result<usize> {
    let revisions = sqlx::query!(
        "SELECT title, body, edited_by, created_at, updated_at FROM page_revisions WHERE page_id = $1
         ORDER BY created_at, id",
        page.id,
    )
    .fetch_all(&mut **tx)
    .await?;
    let current = json!({
        "title": page.title,
        "emoji": page.emoji,
        "template": page.is_template,
        "body": page.body,
    });
    let row = Row {
        created_by: page.created_by,
        updated_by: page.updated_by,
        created_at: page.created_at,
        updated_at: page.updated_at,
        trashed_at: page.trashed_at,
        trashed_by: page.trashed_by,
    };
    let place = Place { board: page.board_id, space, parent };
    let Some((first, rest)) = revisions.split_first() else {
        create(tx, place, page.id, &PAGE, current, &row).await?;
        mark_version(tx, page.id, page.updated_by, page.created_at, page.updated_at).await?;
        return finish(tx, page).await;
    };
    let first_value = json!({ "title": first.title, "body": first.body });
    create(tx, place, page.id, &PAGE, first_value, &row).await?;
    mark_version(tx, page.id, first.edited_by, first.created_at, first.updated_at).await?;
    for revision in rest {
        let value = json!({ "title": revision.title, "body": revision.body });
        if write(tx, page, value, revision.edited_by).await? {
            mark_version(tx, page.id, revision.edited_by, revision.created_at, revision.updated_at).await?;
        }
    }
    // As it is now (its icon and template flag too), if that's more.
    if write(tx, page, current, page.updated_by).await? {
        mark_version(tx, page.id, page.updated_by, page.updated_at, page.updated_at).await?;
    }
    finish(tx, page).await
}

/// Writes `value` into `page`'s document as a change by `by` (or the
/// board's owner, for someone gone); whether it changed anything.
async fn write(
    tx: &mut Transaction<'_, Postgres>,
    page: &OldPage,
    value: Value,
    by: Option<Uuid>,
) -> anyhow::Result<bool> {
    let value = PAGE.parse(value).map_err(|err| anyhow!("page {}: {}", page.id, err.0))?;
    let mut open =
        space_docs::open(tx, page.board_id, page.id).await?.ok_or_else(|| anyhow!("page {} is gone", page.id))?;
    let before = space_doc::version(&open.doc);
    space_doc::write(&open.doc, PAGE.shape(), &value).map_err(|err| anyhow!("page {}: {}", page.id, err.0))?;
    if space_doc::version(&open.doc) == before {
        return Ok(false);
    }
    let owner =
        sqlx::query_scalar!("SELECT owner_id FROM boards WHERE id = $1", page.board_id).fetch_one(&mut **tx).await?;
    // A version of its own, as each revision was.
    space_docs::save_as(tx, &mut open, by.unwrap_or(owner), true).await?;
    Ok(true)
}

/// The latest version of document `id`: by `by`, from `from` to `to`, as
/// the revision it came from was.
async fn mark_version(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    by: Option<Uuid>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE space_doc_versions SET edited_by = $2, created_at = $3, updated_at = $4
         WHERE id = (SELECT id FROM space_doc_versions WHERE doc_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1)",
        id,
        by,
        from,
        to,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The row as the page's was (the writes moved its dates and people), in
/// its place among the pages beside it; how many versions it has.
async fn finish(tx: &mut Transaction<'_, Postgres>, page: &OldPage) -> anyhow::Result<usize> {
    sqlx::query!(
        "UPDATE space_docs SET position = $2, created_by = $3, updated_by = $4, created_at = $5, updated_at = $6,
                               trashed_at = $7, trashed_by = $8
         WHERE id = $1",
        page.id,
        page.position,
        page.created_by,
        page.updated_by,
        page.created_at,
        page.updated_at,
        page.trashed_at,
        page.trashed_by,
    )
    .execute(&mut **tx)
    .await?;
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM space_doc_versions WHERE doc_id = $1"#, page.id)
        .fetch_one(&mut **tx)
        .await?;
    Ok(count as usize)
}

/// LaTeX documents not moved yet: how many, and how many files they had.
async fn latex(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<(usize, usize)> {
    let docs = sqlx::query!(
        "SELECT id, board_id, space_id, title, main_file, position, created_by, updated_by, created_at, updated_at,
                trashed_at, trashed_by
         FROM latex_docs l WHERE NOT EXISTS (SELECT 1 FROM space_docs s WHERE s.id = l.id)
         ORDER BY position, created_at, id"
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut count = 0;
    for doc in &docs {
        let files = sqlx::query!(
            "SELECT id, path, body, object_key, data_size, updated_by, created_at, updated_at
             FROM latex_files WHERE doc_id = $1 ORDER BY path",
            doc.id,
        )
        .fetch_all(&mut **tx)
        .await?;
        count += files.len();
        let texts: Vec<Value> = files
            .iter()
            .filter_map(|file| {
                let body = file.body.as_ref()?;
                Some(json!({ "id": file.id.to_string(), "path": file.path, "body": body }))
            })
            .collect();
        // The file it compiles, or (if that's gone) its first .tex.
        let has = |path: &str| texts.iter().any(|file| file["path"] == path);
        let main = if texts.is_empty() || has(&doc.main_file) {
            doc.main_file.clone()
        } else {
            texts
                .iter()
                .filter_map(|file| file["path"].as_str())
                .find(|path| path.ends_with(".tex"))
                .or_else(|| texts[0]["path"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let value = json!({ "title": doc.title, "main": main, "files": texts });
        let row = Row {
            created_by: doc.created_by,
            updated_by: doc.updated_by,
            created_at: doc.created_at,
            updated_at: doc.updated_at,
            trashed_at: doc.trashed_at,
            trashed_by: doc.trashed_by,
        };
        let place = Place { board: doc.board_id, space: doc.space_id, parent: None };
        create(tx, place, doc.id, &LATEX, value, &row).await?;
        mark_version(tx, doc.id, doc.updated_by, doc.created_at, doc.updated_at).await?;
        sqlx::query!("UPDATE space_docs SET position = $2 WHERE id = $1", doc.id, doc.position)
            .execute(&mut **tx)
            .await?;
        for file in files.iter().filter(|file| file.body.is_none()) {
            let Some(key) = &file.object_key else { continue };
            sqlx::query!(
                "INSERT INTO latex_uploads (id, doc_id, path, object_key, data_size, updated_by, created_at, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                file.id,
                doc.id,
                file.path,
                key,
                file.data_size.unwrap_or(0),
                file.updated_by,
                file.created_at,
                file.updated_at,
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok((docs.len(), count))
}

/// Everything in the old tables is in the new ones, whole.
async fn check(tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<()> {
    let missing = sqlx::query_scalar!(
        r#"SELECT p.id AS "id!" FROM board_pages p
           LEFT JOIN space_docs s ON s.id = p.id AND s.kind = 'page'
           WHERE s.id IS NULL OR s.title <> trim(p.title) OR s.plain_text NOT LIKE '%' || replace(replace(p.body, '\', '\\'), '%', '\%') || '%'
           UNION ALL
           SELECT l.id FROM latex_docs l
           LEFT JOIN space_docs s ON s.id = l.id AND s.kind = 'latex'
           WHERE s.id IS NULL OR s.title <> l.title
              OR s.size <> (SELECT count(*) FROM latex_files f WHERE f.doc_id = l.id AND f.body IS NOT NULL)
              OR (SELECT count(*) FROM latex_uploads u WHERE u.doc_id = l.id)
                 <> (SELECT count(*) FROM latex_files f WHERE f.doc_id = l.id AND f.body IS NULL AND f.object_key IS NOT NULL)"#
    )
    .fetch_all(&mut **tx)
    .await?;
    ensure!(missing.is_empty(), "not moved over whole: {missing:?}");
    Ok(())
}
