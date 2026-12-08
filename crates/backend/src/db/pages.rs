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

use serde_json::Value;
use sqlx::{Acquire, PgPool, Postgres, Transaction, types::Uuid};

use super::{
    boards::lock_board,
    decode, like_escape,
    space_docs::{self, Place},
};
use models::{
    folder::FOLDER,
    page::{PAGE, Page, PageFile, PageSummary, TemplateFill},
    space::SpaceKind,
    space_doc::{self, Kind},
    wiki::{self, PublicWikiPage, PublicWikiView, WikiHit, title_key},
};

/// A page's file, from its document's JSON.
fn file(value: Value) -> sqlx::Result<PageFile> {
    serde_json::from_value(value).map_err(decode)
}

/// A page's JSON, from its file.
fn value(file: &PageFile) -> sqlx::Result<Value> {
    serde_json::to_value(file).map_err(decode)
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
            folder: false,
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

/// A page, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Page>> {
    let Some((file, read)) = space_docs::read_as::<PageFile>(db, board, id, &PAGE).await? else {
        return Ok(None);
    };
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

/// The pages of one space, but those in the trash, in tree order. Callers
/// check the space is the board's and the viewer sees it (or, for the
/// public site, that it's public).
pub async fn in_space(db: &PgPool, space: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.title, d.summary->>'emoji' AS emoji,
                  COALESCE((d.summary->>'template')::boolean, false) AS "is_template!", d.updated_at
           FROM space_docs d
           WHERE d.space_id = $1 AND d.kind = $2 AND d.trashed_at IS NULL
           ORDER BY d.position, d.created_at, d.id"#,
        space,
        PAGE.name(),
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| summary!(row)).collect())
}

/// Whether `space` is one of the board's that holds pages (`PAGE.spaces()`),
/// out of the trash, and `parent`, if given, a page or folder in it out of
/// the trash.
async fn takes_pages(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
) -> sqlx::Result<bool> {
    // What a page may go under.
    let under = [PAGE.name(), FOLDER.name()];
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces
                          WHERE id = $2 AND board_id = $1 AND kind = ANY($4) AND trashed_at IS NULL)
                  AND ($3::uuid IS NULL
                       OR EXISTS (SELECT 1 FROM space_docs
                                  WHERE id = $3 AND space_id = $2 AND kind = ANY($5) AND trashed_at IS NULL))
                  AS "takes!""#,
        board,
        space,
        parent,
        PAGE.spaces() as &[SpaceKind],
        &under as &[&str],
    )
    .fetch_one(&mut **tx)
    .await
}

/// Adds a page to `space`, under `parent` if given and after the pages
/// already there, holding `title` and `body` (already validated), and
/// returns its id. `None` if the space isn't one of the board's that holds
/// pages, or is in the trash, or the parent isn't a page or folder in it
/// (or is in the trash).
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
    let page = PAGE.parse(value(&file)?).map_err(decode)?;
    let id = Uuid::new_v4();
    space_docs::create(&mut tx, Place { board, space, parent }, id, &PAGE, &page, by).await?;
    tx.commit().await?;
    Ok(Some(id))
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
/// order. Empty if there's no such page, or it's in the trash. One
/// statement, each page's snapshot with its edits.
async fn tree(tx: &mut Transaction<'_, Postgres>, board: Uuid, id: Uuid) -> sqlx::Result<Vec<Copied>> {
    // `UNION ALL` with a depth cap, in case of a loop.
    let rows = sqlx::query!(
        r#"WITH RECURSIVE sub AS (
               SELECT d.id, d.space_id, d.parent_id, d.position, d.created_at, 0 AS depth
               FROM space_docs d JOIN spaces s ON s.id = d.space_id
               WHERE d.board_id = $1 AND d.id = $2 AND d.kind = $3
                 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
               UNION ALL
               SELECT d.id, d.space_id, d.parent_id, d.position, d.created_at, sub.depth + 1
               FROM space_docs d JOIN sub ON d.parent_id = sub.id
               WHERE d.kind = $3 AND d.trashed_at IS NULL AND sub.depth < 100
           )
           SELECT sub.id AS "id!", sub.space_id AS "space_id!", sub.parent_id, d.snapshot,
                  ARRAY(SELECT e.edit FROM space_doc_edits e WHERE e.doc_id = d.id AND e.seq > d.folded
                        ORDER BY e.seq) AS "edits!"
           FROM sub JOIN space_docs d ON d.id = sub.id
           ORDER BY sub.depth, sub.position, sub.created_at, sub.id"#,
        board,
        id,
        PAGE.name(),
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.into_iter()
        .map(|row| {
            let doc = space_docs::assemble(&row.snapshot, &row.edits)?;
            Ok(Copied { id: row.id, space: row.space_id, parent: row.parent_id, file: file(space_doc::read(&doc))? })
        })
        .collect()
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
        let file = PAGE.parse(value(&page.file)?).map_err(decode)?;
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
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        space,
        parent,
    )
    .fetch_all(&mut *tx)
    .await?;
    let next = siblings.iter().skip_while(|sibling| **sibling != id).nth(1).copied();
    let copy = copy(&mut tx, board, space, parent, pages, by).await?;
    if let Some(copy) = copy {
        space_docs::place_in(&mut tx, board, copy, &PAGE, None, parent, next).await?;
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

/// The pages in the same space as `page` that link to it (`[[its
/// title]]`), in no particular order (callers sort them;
/// `wiki::sort_by_reading`). None for an untitled page. Callers check the
/// reader sees the space.
pub async fn linked_from(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let Some(target) = sqlx::query!(
        "SELECT space_id, title FROM space_docs WHERE board_id = $1 AND id = $2 AND kind = $3",
        board,
        page,
        PAGE.name(),
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(Vec::new());
    };
    linking_to(db, target.space_id, page, &target.title).await
}

/// `linked_from` for a page already read: `page`, titled `title`, in
/// `space`. One lookup in what each page links to (`space_docs.wiki_links`,
/// `Kind::wiki_links`), however big the wiki.
pub async fn linking_to(db: &PgPool, space: Uuid, page: Uuid, title: &str) -> sqlx::Result<Vec<PageSummary>> {
    let key = title_key(title);
    if key.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query!(
        r#"SELECT d.id, d.space_id, d.parent_id, d.title, d.summary->>'emoji' AS emoji,
                  COALESCE((d.summary->>'template')::boolean, false) AS "is_template!", d.updated_at
           FROM space_docs d
           WHERE d.space_id = $1 AND d.kind = $3 AND d.id <> $2 AND d.trashed_at IS NULL
             AND d.wiki_links @> ARRAY[$4::text]
           ORDER BY d.position, d.created_at, d.id"#,
        space,
        page,
        PAGE.name(),
        key,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| summary!(row)).collect())
}

/// A public space and the page open in it, for anyone: `page`, or a
/// wiki's home page when that's `None` (a diagram, slides or study space
/// opens at its own index, with no page). `None` unless the space is
/// public and out of the trash, and the page is one of its pages out of
/// the trash. Who wrote the page is left out.
pub async fn public_wiki_view(db: &PgPool, space: Uuid, page: Option<Uuid>) -> sqlx::Result<Option<PublicWikiView>> {
    let Some(wiki) = super::spaces::public_wiki(db, space).await? else {
        return Ok(None);
    };
    let home = || {
        (wiki.space.kind == SpaceKind::Wiki)
            .then(|| wiki::home(&wiki.pages, wiki.space.home_page).map(|home| home.id))
            .flatten()
    };
    let Some(open) = page.or_else(home) else {
        return Ok(Some(PublicWikiView { wiki, page: None }));
    };
    // Its pages are those out of the trash, in this space.
    if !wiki.pages.iter().any(|listed| listed.id == open) {
        return Ok(None);
    }
    let Some(mut found) = find(db, wiki.space.board_id, open).await? else {
        return Ok(None);
    };
    if found.space_id != space || found.trashed_at.is_some() {
        return Ok(None);
    }
    found.created_by = None;
    found.updated_by = None;
    let mut linked_from = linking_to(db, space, open, &found.title).await?;
    wiki::sort_by_reading(&wiki.pages, &mut linked_from);
    Ok(Some(PublicWikiView { wiki, page: Some(PublicWikiPage { page: found, linked_from }) }))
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
           WHERE d.board_id = $1 AND d.kind = $5 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND d.plain_text ILIKE $2
             AND space_visible(s.id, s.private_to, s.members_only, $4)
           ORDER BY d.title ILIKE $2 DESC, d.updated_at DESC
           LIMIT $3"#,
        board,
        pattern,
        limit,
        viewer,
        PAGE.name(),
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
           WHERE d.space_id = $1 AND d.kind = $5 AND d.trashed_at IS NULL AND s.trashed_at IS NULL
             AND d.plain_text ILIKE $2
             AND CASE WHEN $3::uuid IS NULL THEN s.is_public ELSE d.board_id = $3 END
           ORDER BY d.title ILIKE $2 DESC, d.updated_at DESC, d.id
           LIMIT $4"#,
        space,
        pattern,
        board,
        limit,
        PAGE.name(),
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
