//! A board's pages, in its spaces (pages, wikis, and study spaces' notes),
//! which are space documents (`db::space_docs`, `models::page::PAGE`): a
//! title, a Markdown body, an icon and whether it's a template. Callers
//! check the person is on the board and may do what they ask (see
//! `actions::pages`); pages are found by board and id, so one board's
//! can't be reached through another's, and a page can only sit under a
//! page in its own space (`space_docs.parent_id`).
//!
//! A page in the trash is out of the tree, with every page under it, and
//! can't be edited; it can still be opened, put back or deleted for good.
//! Pages trashed together share a `trashed_at`, which is how `restore`
//! knows what to bring back with one. A page whose space is in the trash
//! is out of sight the same way (see `db::spaces`), and can't be edited
//! either.
//!
//! Pages beside each other (under the same parent, in the same space) keep
//! the order they were dragged into (`space_docs.position`,
//! `space_docs::place`); a new one goes last, and a copy right after its
//! original.
//!
//! Every stretch of someone's editing is a version of the document
//! (`space_docs::versions`), which the page's history lists as revisions.

use serde_json::Value;
use sqlx::{Acquire, PgPool, Postgres, Transaction, types::Uuid};

use super::{
    boards::lock_board,
    space_docs::{self, Changed, Place},
};
use models::{
    page::{PAGE, Page, PageFile, PageSummary, Revision, RevisionView, TemplateFill, TrashedPage, line_diff},
    space_doc::{self, Kind},
    user::PublicUser,
    wiki::{self, WikiHit, link_targets, title_key},
};

/// A page's file, from its document's JSON.
fn file(value: Value) -> sqlx::Result<PageFile> {
    serde_json::from_value(value).map_err(|err| sqlx::Error::Decode(err.into()))
}

/// A page's JSON, from its file.
fn value(file: &PageFile) -> sqlx::Result<Value> {
    serde_json::to_value(file).map_err(|err| sqlx::Error::Decode(err.into()))
}

/// A `PageSummary` from a row with its columns. Each `query!` has its own
/// row type, hence a macro.
macro_rules! summary {
    ($row:expr) => {{
        let row = $row;
        PageSummary {
            id: row.id,
            space_id: row.space_id,
            parent_id: row.parent_id,
            title: row.title,
            emoji: row.emoji,
            is_template: row.is_template,
            // Who sees a page is who sees its space.
            updated_at: row.updated_at,
        }
    }};
}

/// A page's body, from the plain text its row keeps (`PAGE`'s
/// `plain_text`: the title, a blank line, the body).
pub fn body_in<'a>(title: &str, plain_text: &'a str) -> &'a str {
    if title.is_empty() {
        return plain_text;
    }
    match plain_text.strip_prefix(title) {
        Some(rest) => rest.strip_prefix("\n\n").unwrap_or(rest),
        None => plain_text,
    }
}

/// Every page on the board but those in the trash (or in a space that is)
/// and those in a space `viewer` can't see, each page's children in their
/// order; `space_id` and `parent_id` make the trees.
pub async fn list(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.title, d.summary->>'emoji' AS emoji,
                  COALESCE((d.summary->>'template')::boolean, false) AS "is_template!", d.updated_at
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.kind = 'page' AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY d.position, d.created_at, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| summary!(row)).collect())
}

/// A page, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Page>> {
    let Some(read) = space_docs::read(db, board, id).await? else {
        return Ok(None);
    };
    if read.kind.name() != PAGE.name() {
        return Ok(None);
    }
    let file = file(read.value)?;
    Ok(Some(Page {
        id,
        board_id: board,
        space_id: read.space,
        parent_id: read.parent,
        title: file.title,
        emoji: file.emoji,
        is_template: file.template,
        body: file.body,
        created_by: read.created_by,
        updated_by: read.updated_by,
        created_at: read.created_at,
        updated_at: read.updated_at,
        trashed_at: read.trashed_at,
    }))
}

/// Whether `id` is a page on `board`.
async fn is_page(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = 'page') AS "is!""#,
        board,
        id,
    )
    .fetch_one(db)
    .await
}

/// The pages of one space, but those in the trash, in tree order. Callers
/// check the space is the board's and the viewer sees it (or, for the
/// public site, that it's public).
pub async fn in_space(db: &PgPool, space: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.title, d.summary->>'emoji' AS emoji,
                  COALESCE((d.summary->>'template')::boolean, false) AS "is_template!", d.updated_at
           FROM space_docs d
           WHERE d.space_id = $1 AND d.kind = 'page' AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| summary!(row)).collect())
}

/// Whether `space` is one of the board's that holds pages (`PAGE.spaces()`),
/// out of the trash, and `parent`, if given, a page in it out of the trash.
async fn takes_pages(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces
                          WHERE id = $2 AND board_id = $1 AND kind IN ('pages', 'wiki', 'study') AND trashed_at IS NULL)
                  AND ($3::uuid IS NULL
                       OR EXISTS (SELECT 1 FROM space_docs
                                  WHERE id = $3 AND space_id = $2 AND kind = 'page' AND trashed_at IS NULL))
                  AS "takes!""#,
        board,
        space,
        parent,
    )
    .fetch_one(&mut **tx)
    .await
}

/// Adds a page to `space`, under `parent` if given and after the pages
/// already there, holding `title` and `body` (already validated), and
/// returns its id. `None` if the space isn't one of the board's that holds
/// pages, or is in the trash, or the parent isn't a page in it (or is in
/// the trash).
pub async fn create(
    db: impl Acquire<'_, Database = Postgres>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    by: Uuid,
    title: &str,
    body: &str,
) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    if !takes_pages(&mut tx, board, space, parent).await? {
        return Ok(None);
    }
    let file = PageFile { title: title.to_owned(), emoji: None, template: false, body: body.to_owned() };
    let page = PAGE.parse(value(&file)?).map_err(|err| sqlx::Error::Decode(err.0.into()))?;
    let id = Uuid::new_v4();
    space_docs::create(&mut tx, Place { board, space, parent }, id, &PAGE, &page, by).await?;
    tx.commit().await?;
    Ok(Some(id))
}

/// What a save does to a page's body.
#[derive(Clone, Copy, Debug)]
pub enum Body<'a> {
    Keep,
    Replace(&'a str),
    /// Added after what's there, a blank line between.
    Append(&'a str),
}

/// Saves a new title (if given) and body, by `by`, as an edit made on the
/// page as it is now, so what others are typing stays. `Refused` with why
/// if what it comes to breaks a page's rules (too long); `Gone` if there's
/// no such page, or it (or its space) is in the trash.
pub async fn edit(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    by: Uuid,
    title: Option<&str>,
    body: Body<'_>,
) -> sqlx::Result<Changed<()>> {
    space_docs::change(db, board, id, &PAGE, by, |page| {
        if let Some(title) = title {
            page["title"] = Value::String(title.to_owned());
        }
        let now = page["body"].as_str().unwrap_or_default();
        let body = match body {
            Body::Keep => return Ok(()),
            Body::Replace(body) => body.to_owned(),
            Body::Append(more) if now.trim().is_empty() => more.to_owned(),
            Body::Append(more) => format!("{}\n\n{more}", now.trim_end()),
        };
        page["body"] = Value::String(body);
        Ok(())
    })
    .await
}

/// `edit`ing the title and body to `title` and `body` (already
/// validated). False if there's no such page, or it (or its space) is in
/// the trash.
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str, body: &str) -> sqlx::Result<bool> {
    Ok(edit(db, board, id, by, Some(title), Body::Replace(body)).await? == Changed::Done(()))
}

/// Gives the page an icon (`emoji`, already cleaned), or takes it away
/// (`None`), by `by`. `Gone` if there's no such page, or it (or its
/// space) is in the trash.
pub async fn set_emoji(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, emoji: Option<&str>) -> sqlx::Result<Changed<()>> {
    space_docs::change(db, board, id, &PAGE, by, |page| {
        match emoji {
            Some(emoji) => page["emoji"] = Value::String(emoji.to_owned()),
            None => {
                if let Value::Object(page) = page {
                    page.remove("emoji");
                }
            }
        }
        Ok(())
    })
    .await
}

/// Makes the page a template, or stops it being one, by `by`. `Gone` if
/// there's no such page, or it (or its space) is in the trash.
pub async fn set_template(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, template: bool) -> sqlx::Result<Changed<()>> {
    space_docs::change(db, board, id, &PAGE, by, |page| {
        page["template"] = Value::Bool(template);
        Ok(())
    })
    .await
}

/// A page and the pages under it, as copies are made from them.
struct Copied {
    id: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    file: PageFile,
}

/// Page `id` on `board` and every page under it, out of the trash (and
/// its space too), parents before their children and siblings in their
/// order. Empty if there's no such page, or it's in the trash.
async fn tree(tx: &mut Transaction<'_, Postgres>, board: Uuid, id: Uuid) -> sqlx::Result<Vec<Copied>> {
    // `UNION ALL` with a depth cap, in case of a loop.
    let rows = sqlx::query!(
        r#"WITH RECURSIVE sub AS (
               SELECT d.id, d.space_id, d.parent_id, d.position, d.created_at, 0 AS depth
               FROM space_docs d JOIN spaces s ON s.id = d.space_id
               WHERE d.board_id = $1 AND d.id = $2 AND d.kind = 'page'
                 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
               UNION ALL
               SELECT d.id, d.space_id, d.parent_id, d.position, d.created_at, sub.depth + 1
               FROM space_docs d JOIN sub ON d.parent_id = sub.id
               WHERE d.kind = 'page' AND d.trashed_at IS NULL AND sub.depth < 100
           )
           SELECT sub.id AS "id!", sub.space_id AS "space_id!", sub.parent_id, d.snapshot, d.folded
           FROM sub JOIN space_docs d ON d.id = sub.id
           ORDER BY sub.depth, sub.position, sub.created_at, sub.id"#,
        board,
        id,
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut pages = Vec::with_capacity(rows.len());
    for row in rows {
        let doc = space_docs::load(&mut *tx, row.id, &row.snapshot, row.folded).await?;
        pages.push(Copied {
            id: row.id,
            space: row.space_id,
            parent: row.parent_id,
            file: file(space_doc::read(&doc))?,
        });
    }
    Ok(pages)
}

/// Makes a copy of each of `pages` (`tree`'s), by `by`, the first in
/// `space` under `parent` and the rest under their own parents' copies.
/// Returns the first copy's id.
async fn copy(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    pages: Vec<Copied>,
    by: Uuid,
) -> sqlx::Result<Option<Uuid>> {
    let mut copies: Vec<(Uuid, Uuid)> = Vec::with_capacity(pages.len());
    for page in pages {
        let under = match copies.is_empty() {
            true => parent,
            false => copies.iter().find(|(old, _)| Some(*old) == page.parent).map(|(_, new)| *new),
        };
        let copy = Uuid::new_v4();
        let file = PAGE.parse(value(&page.file)?).map_err(|err| sqlx::Error::Decode(err.0.into()))?;
        space_docs::create(tx, Place { board, space, parent: under }, copy, &PAGE, &file, by).await?;
        copies.push((page.id, copy));
    }
    Ok(copies.first().map(|(_, copy)| *copy))
}

/// Copies the page, and every page under it, right after it; the copy's
/// title says it's one (`Page::copy_title`), and the copies aren't
/// templates. Returns the copy's id, or `None` if there's no such page or
/// it (or its space) is in the trash.
pub async fn duplicate(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = lock_board(db, board).await?;
    let mut pages = tree(&mut tx, board, id).await?;
    let Some(original) = pages.first_mut() else {
        return Ok(None);
    };
    original.file.title = Page::copy_title(&original.file.title);
    let (space, parent) = (original.space, original.parent);
    for page in &mut pages {
        page.file.template = false;
    }
    // What comes after the original, for the copy to go before.
    let siblings = sqlx::query_scalar!(
        "SELECT id FROM space_docs
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND kind = 'page' AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        space,
        parent,
    )
    .fetch_all(&mut *tx)
    .await?;
    let next = siblings.iter().skip_while(|sibling| **sibling != id).nth(1).copied();
    let copy = copy(&mut tx, board, space, parent, pages, by).await?;
    if let Some(copy) = copy {
        space_docs::place_in(&mut tx, board, copy, &PAGE, parent, next).await?;
    }
    tx.commit().await?;
    Ok(copy)
}

/// A new page made from template `template`: a copy of it, with copies of
/// the pages under it, in `space` (under `parent` if given, after the
/// pages already there), every title and body with its placeholders filled
/// in (`fill`), by `by`. The copies aren't templates. Returns the new
/// page's id; `None` if the template isn't a page on the board out of the
/// trash (it needn't be marked as one: it's whatever page was picked), or
/// `space` can't take it (see `create`). Callers check `by` may read the
/// template and edit in `space`. A filled body too long to be a page is cut
/// to fit.
pub async fn create_from_template(
    db: &PgPool,
    board: Uuid,
    template: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    by: Uuid,
    fill: &TemplateFill,
) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    if !takes_pages(&mut tx, board, space, parent).await? {
        return Ok(None);
    }
    let mut pages = tree(&mut tx, board, template).await?;
    for page in &mut pages {
        page.file.title = fill.title(&page.file.title);
        page.file.body = fill.fill(&page.file.body).chars().take(Page::MAX_BODY).collect();
        page.file.template = false;
    }
    let made = copy(&mut tx, board, space, parent, pages, by).await?;
    tx.commit().await?;
    Ok(made)
}

/// Moves a page, with the pages under it, under `parent` (or to the top of
/// its space), just before page `before` there, or last if that's `None`
/// (or isn't there). False if there's no such page, it (or its space) is in
/// the trash, or `parent` can't take it: not a page in the same space, in
/// the trash, or the page itself or one under it.
pub async fn place(
    db: &PgPool,
    board: Uuid,
    id: Uuid,
    parent: Option<Uuid>,
    before: Option<Uuid>,
) -> sqlx::Result<bool> {
    space_docs::place(db, board, id, &PAGE, parent, before).await
}

/// Moves the page, and every page under it, to the trash
/// (`space_docs::trash`). False if there's no such page, or it's there
/// already.
pub async fn trash(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    space_docs::trash(db, board, id, &PAGE, by).await
}

/// What's in the board's trash, most recently trashed first: each page that
/// went in on its own, not the pages that went in with it. Pages in a space
/// that's in the trash come back with the space, so they aren't listed,
/// nor are those in a space `viewer` can't see.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedPage>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.summary->>'emoji' AS emoji, d.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url,
                  (SELECT count(*) FROM space_docs c
                   WHERE c.space_id = d.space_id AND c.kind = 'page' AND c.trashed_at = d.trashed_at AND c.id <> d.id)
                  AS "inside!"
           FROM space_docs d
           JOIN spaces s ON s.id = d.space_id
           LEFT JOIN space_docs up ON up.id = d.parent_id
           LEFT JOIN users u ON u.id = d.trashed_by
           WHERE d.board_id = $1 AND d.kind = 'page' AND d.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND (up.id IS NULL OR up.trashed_at IS DISTINCT FROM d.trashed_at)
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY d.trashed_at DESC, d.id"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedPage {
            id: row.id,
            space_id: row.space_id,
            title: row.title,
            emoji: row.emoji,
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            inside: row.inside,
        })
        .collect())
}

/// Takes the page out of the trash, with the pages that went in with it.
/// If the page it was in is still in the trash, it comes back at the top
/// instead (`space_docs::restore`). False if there's no such page in the
/// trash.
pub async fn restore(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    space_docs::restore(db, board, id, &PAGE).await
}

/// Deletes the page for good, with every page under it. Only from the
/// trash: false if there's no such page there.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    space_docs::delete(db, board, id, &PAGE).await
}

/// A version of a page's document, as its history lists it.
fn as_revision(version: space_docs::Version) -> Revision {
    Revision {
        id: version.id,
        title: version.title,
        edited_by: version.edited_by,
        created_at: version.created_at,
        updated_at: version.updated_at,
    }
}

/// The page's history, newest first; the first is the page as it is now.
/// `None` if there's no such page.
pub async fn history(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Option<Vec<Revision>>> {
    if !is_page(db, board, page).await? {
        return Ok(None);
    }
    let versions = space_docs::versions(db, board, page).await?;
    Ok(versions.map(|versions| versions.into_iter().map(as_revision).collect()))
}

/// What a page said at one version: its title and body.
fn said(value: &Value) -> (String, String) {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    (text("title"), text("body"))
}

/// One revision in full, with what it changed from the one before it.
pub async fn revision(db: &PgPool, board: Uuid, page: Uuid, id: Uuid) -> sqlx::Result<Option<RevisionView>> {
    if !is_page(db, board, page).await? {
        return Ok(None);
    }
    let Some((version, value, before)) = space_docs::at_version(db, board, page, id).await? else {
        return Ok(None);
    };
    let (title, body) = said(&value);
    let (old_title, old_body) = before.as_ref().map(said).unzip();
    Ok(Some(RevisionView {
        revision: as_revision(version),
        diff: line_diff(old_body.as_deref().unwrap_or(""), &body),
        old_title: old_title.filter(|old| *old != title),
        body,
    }))
}

/// Puts the page's title and body back to what revision `id` said, as a
/// new edit by `by` and a revision of its own, so nothing after it is
/// lost. False if there's no such revision, or the page (or its space) is
/// in the trash.
pub async fn restore_revision(db: &PgPool, board: Uuid, page: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    if !is_page(db, board, page).await? {
        return Ok(false);
    }
    let Some((_, value, _)) = space_docs::at_version(db, board, page, id).await? else {
        return Ok(false);
    };
    let (title, body) = said(&value);
    let restored = space_docs::change_apart(db, board, page, &PAGE, by, |page| {
        page["title"] = Value::String(title);
        page["body"] = Value::String(body);
        Ok(())
    })
    .await?;
    Ok(restored == Changed::Done(()))
}

/// The pages in the same space as `page` that link to it (`[[its
/// title]]`), in no particular order (callers sort them;
/// `wiki::sort_by_reading`). None for an untitled page. Callers check the
/// reader sees the space.
pub async fn linked_from(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let Some(target) = sqlx::query!(
        "SELECT space_id, title FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = 'page'",
        board,
        page,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(Vec::new());
    };
    if target.title.trim().is_empty() {
        return Ok(Vec::new());
    }
    let key = title_key(&target.title);
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.title, d.summary->>'emoji' AS emoji,
                  COALESCE((d.summary->>'template')::boolean, false) AS "is_template!", d.updated_at, d.plain_text
           FROM space_docs d
           WHERE d.space_id = $1 AND d.kind = 'page' AND d.id <> $2 AND d.trashed_at IS NULL
             AND d.plain_text LIKE '%[[%'
           ORDER BY d.position, d.created_at, d.id"#,
        target.space_id,
        page,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| link_targets(body_in(&row.title, &row.plain_text)).contains(&key))
        .map(|row| summary!(row))
        .collect())
}

/// A page that matched a search, with a bit of its text around the match.
pub struct Found {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub snippet: String,
}

/// How long a search's snippets are, in characters.
const SNIPPET: usize = 200;

/// Pages on the board whose title or body contains `text` (ignoring case),
/// out of the trash and not in a space `viewer` can't see, titles matching
/// first, then the most recently edited.
pub async fn search(db: &PgPool, board: Uuid, viewer: Uuid, text: &str, limit: i64) -> sqlx::Result<Vec<Found>> {
    let pattern = format!("%{}%", like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.title, d.plain_text
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.board_id = $1 AND d.kind = 'page' AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND d.plain_text ILIKE $2
             AND space_visible(s.id, s.private_to, s.members_only, $4)
           ORDER BY d.title ILIKE $2 DESC, d.updated_at DESC
           LIMIT $3"#,
        board,
        pattern,
        limit,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Found {
            snippet: wiki::snippet(body_in(&row.title, &row.plain_text), text, SNIPPET),
            id: row.id,
            space_id: row.space_id,
            title: row.title,
        })
        .collect())
}

/// How long a wiki search's snippets are, in characters.
const WIKI_SNIPPET: usize = 140;

/// Pages in the wiki `space` whose title or body contains `text` (ignoring
/// case; `wiki::search_text`), out of the trash, titles matching first,
/// then the most recently edited, each with a snippet around the match.
/// `board` is the space's board, for someone on it already let into the
/// space. `None` is the public: nothing unless the space is public.
pub async fn search_wiki(
    db: &PgPool,
    space: Uuid,
    board: Option<Uuid>,
    text: &str,
    limit: i64,
) -> sqlx::Result<Vec<WikiHit>> {
    let pattern = format!("%{}%", like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT d.id, d.title, d.summary->>'emoji' AS emoji, d.plain_text
           FROM space_docs d JOIN spaces s ON s.id = d.space_id
           WHERE d.space_id = $1 AND d.kind = 'page' AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND d.plain_text ILIKE $2
             AND CASE WHEN $3::uuid IS NULL THEN s.is_public ELSE d.board_id = $3 END
           ORDER BY d.title ILIKE $2 DESC, d.updated_at DESC, d.id
           LIMIT $4"#,
        space,
        pattern,
        board,
        limit,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| WikiHit {
            snippet: wiki::snippet(body_in(&row.title, &row.plain_text), text, WIKI_SNIPPET),
            id: row.id,
            title: row.title,
            emoji: row.emoji,
        })
        .collect())
}

/// `text` with LIKE's wildcards taken literally.
pub fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
