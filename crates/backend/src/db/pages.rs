//! A board's pages, in its spaces (pages, wikis, and study spaces' notes).
//! Callers check the person is on the board and may do what they ask (see
//! `api::boards::ensure_can`); pages are found by board and id, so one
//! board's can't be reached through another's, and a page can only sit
//! under a page in its own space.
//!
//! A page in the trash is out of the tree, with every page under it, and
//! can't be edited; it can still be opened, put back or deleted for good.
//! Pages trashed together share a `trashed_at`, which is how `restore`
//! knows what to bring back with one. A page whose space is in the trash
//! is out of sight the same way (see `db::spaces`), and can't be edited
//! either.
//!
//! Pages beside each other (under the same parent, in the same space) keep
//! the order they were dragged into (`position`); a new one goes last, and
//! a copy right after its original.
//!
//! Every change to a title or body is kept in `page_revisions`
//! (`record`).

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use models::{
    order::insert_before,
    page::{Page, PageSummary, Revision, RevisionView, Saved, TrashedPage, line_diff},
    user::PublicUser,
    wiki::{link_targets, title_key},
};
use super::{Affects, boards::lock_board, trash::trash_ops};

/// How long one person's saves keep going into the same revision, in
/// minutes, measured from their last save.
const REVISION_WINDOW_MINUTES: i32 = 10;

/// The most revisions a page keeps; older ones go.
const MAX_REVISIONS: i64 = 200;

/// Every page on the board but those in the trash (or in a space that is),
/// or in someone else's private space, each page's children in their
/// order; `space_id` and `parent_id` make the trees.
pub async fn list(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    sqlx::query_as!(
        PageSummary,
        "SELECT p.id, p.space_id, p.parent_id, p.title, p.updated_at
         FROM board_pages p JOIN spaces s ON s.id = p.space_id
         WHERE p.board_id = $1 AND p.trashed_at IS NULL AND s.trashed_at IS NULL
           AND space_visible(s.id, s.private_to, s.members_only, $2)
         ORDER BY p.position, p.created_at, p.id",
        board,
        viewer,
    )
    .fetch_all(db)
    .await
}

pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Page>> {
    let row = sqlx::query!(
        r#"SELECT p.id, p.board_id, p.space_id, p.parent_id, p.title, p.body, p.created_at, p.updated_at, p.trashed_at, p.version,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url,
                  u.id AS "u_id?", u.username AS u_username, u.avatar_url AS u_avatar_url
           FROM board_pages p
           LEFT JOIN users c ON c.id = p.created_by
           LEFT JOIN users u ON u.id = p.updated_by
           WHERE p.board_id = $1 AND p.id = $2"#,
        board,
        id,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| Page {
        id: row.id,
        board_id: row.board_id,
        space_id: row.space_id,
        parent_id: row.parent_id,
        title: row.title,
        body: row.body,
        created_by: PublicUser::maybe(row.c_id, row.c_username, row.c_avatar_url),
        updated_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        created_at: row.created_at,
        updated_at: row.updated_at,
        trashed_at: row.trashed_at,
        version: row.version,
    }))
}

/// The pages of one space, but those in the trash, in tree order. Callers
/// check the space is the board's.
pub async fn in_space(db: &PgPool, space: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    sqlx::query_as!(
        PageSummary,
        "SELECT id, space_id, parent_id, title, updated_at FROM board_pages
         WHERE space_id = $1 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        space,
    )
    .fetch_all(db)
    .await
}

/// Adds a page to `space`, under `parent` if given and after the pages
/// already there, and returns its id. `None` if the space isn't one of the
/// board's that holds pages, or is in the trash, or the parent isn't a
/// page in it (or is in the trash). `title` is already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    space: Uuid,
    parent: Option<Uuid>,
    by: Uuid,
    title: &str,
) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO board_pages (board_id, space_id, parent_id, title, created_by, updated_by, position)
         SELECT $1, $2, $3, $4, $5, $5,
                (SELECT COALESCE(max(position), -1) + 1 FROM board_pages
                 WHERE space_id = $2 AND parent_id IS NOT DISTINCT FROM $3 AND trashed_at IS NULL)
         WHERE EXISTS (SELECT 1 FROM spaces
                       WHERE id = $2 AND board_id = $1 AND kind IN ('pages', 'wiki', 'study') AND trashed_at IS NULL)
           AND ($3::uuid IS NULL
                OR EXISTS (SELECT 1 FROM board_pages WHERE id = $3 AND space_id = $2 AND trashed_at IS NULL))
         RETURNING id",
        board,
        space,
        parent,
        title,
        by,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(id) = id
        && !title.is_empty()
    {
        record(&mut tx, id, by, true).await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// A page's version (see `Page::version`), so an open editor can tell
/// when someone else saved.
pub async fn version(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<i32>> {
    sqlx::query_scalar!("SELECT version FROM board_pages WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await
}

/// Saves the title and body over version `base`, and keeps them in the
/// page's history: `Saved::Saved` with the page as saved. If someone saved
/// since, it's left as they had it and comes back as `Saved::Behind`.
/// `None` if there's no such page, or it (or its space) is in the trash.
/// Already validated.
pub async fn save_over(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, base: i32, title: &str, body: &str) -> sqlx::Result<Option<Saved>> {
    let mut tx = db.begin().await?;
    let saved = sqlx::query!(
        "UPDATE board_pages p SET title = $4, body = $5, updated_by = $6
         WHERE p.board_id = $1 AND p.id = $2 AND p.version = $3 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        base,
        title,
        body,
        by,
    )
    .one(&mut *tx)
    .await?;
    if saved {
        record(&mut tx, id, by, true).await?;
    }
    tx.commit().await?;
    let Some(page) = find(db, board, id).await? else {
        return Ok(None);
    };
    if saved {
        return Ok(Some(Saved::Saved { page }));
    }
    // Not saved: gone, in the trash, or someone got there first.
    let live = page.trashed_at.is_none()
        && sqlx::query_scalar!(
            r#"SELECT s.trashed_at IS NULL AS "live!" FROM spaces s WHERE s.id = $1"#,
            page.space_id,
        )
        .fetch_one(db)
        .await?;
    Ok(live.then_some(Saved::Behind { latest: page }))
}

/// Saves the title and body, and keeps them in the page's history. False
/// if there's no such page, or it (or its space) is in the trash. Already
/// validated. This one doesn't check the version: whatever's there is
/// replaced (see `save_over`).
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str, body: &str) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let saved = sqlx::query!(
        "UPDATE board_pages p SET title = $3, body = $4, updated_by = $5
         WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
        body,
        by,
    )
    .one(&mut *tx)
    .await?;
    if saved {
        record(&mut tx, id, by, true).await?;
    }
    tx.commit().await?;
    Ok(saved)
}

/// Gives the page a new title, leaving its body be. False if there's no
/// such page, or it (or its space) is in the trash. Already validated.
pub async fn rename(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let renamed = sqlx::query!(
        "UPDATE board_pages p SET title = $3, updated_by = $4
         WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)",
        board,
        id,
        title,
        by,
    )
    .one(&mut *tx)
    .await?;
    if renamed {
        record(&mut tx, id, by, true).await?;
    }
    tx.commit().await?;
    Ok(renamed)
}

/// Keeps the page as it is now in its history. With `coalesce`, if the
/// newest revision is `by`'s and they saved it lately, that one's brought
/// up to date instead of adding another, so typing doesn't add one per
/// pause. Old revisions past `MAX_REVISIONS` go.
pub(crate) async fn record(tx: &mut Transaction<'_, Postgres>, page: Uuid, by: Uuid, coalesce: bool) -> sqlx::Result<()> {
    let updated = if coalesce {
        sqlx::query!(
            "UPDATE page_revisions r SET title = p.title, body = p.body, updated_at = now()
             FROM board_pages p
             WHERE p.id = $1 AND r.id = (
                 SELECT id FROM page_revisions WHERE page_id = $1
                 ORDER BY created_at DESC, id DESC LIMIT 1
             )
               AND r.edited_by = $2 AND r.updated_at > now() - make_interval(mins => $3)",
            page,
            by,
            REVISION_WINDOW_MINUTES,
        )
        .execute(&mut **tx)
        .await?
        .rows_affected()
            == 1
    } else {
        false
    };
    if !updated {
        // `clock_timestamp`, so a revision added in the same transaction
        // as another (a restore after a save) still comes after it.
        sqlx::query!(
            "INSERT INTO page_revisions (page_id, title, body, edited_by, created_at, updated_at)
             SELECT id, title, body, $2, clock_timestamp(), clock_timestamp() FROM board_pages WHERE id = $1",
            page,
            by,
        )
        .execute(&mut **tx)
        .await?;
        sqlx::query!(
            "DELETE FROM page_revisions WHERE page_id = $1 AND id NOT IN (
                 SELECT id FROM page_revisions WHERE page_id = $1
                 ORDER BY created_at DESC, id DESC LIMIT $2
             )",
            page,
            MAX_REVISIONS,
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Copies the page, and every page under it, right after it; the copy's
/// title says it's one (`Page::copy_title`). Returns the copy's id, or `None` if
/// there's no such page or it (or its space) is in the trash.
pub async fn duplicate(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    // Parents before their children, and siblings oldest first, so the
    // copies come out in the same order. `UNION ALL` with a depth cap, in
    // case of a cycle.
    let pages = sqlx::query!(
        r#"WITH RECURSIVE sub AS (
               SELECT p.id, p.space_id, p.parent_id, p.title, p.body, p.position, p.created_at, 0 AS depth
               FROM board_pages p JOIN spaces s ON s.id = p.space_id
               WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL AND s.trashed_at IS NULL
               UNION ALL
               SELECT p.id, p.space_id, p.parent_id, p.title, p.body, p.position, p.created_at, sub.depth + 1
               FROM board_pages p JOIN sub ON p.parent_id = sub.id
               WHERE p.trashed_at IS NULL AND sub.depth < 100
           )
           SELECT id AS "id!", space_id AS "space_id!", parent_id, title AS "title!", body AS "body!",
                  position AS "position!"
           FROM sub ORDER BY depth, position, created_at, id"#,
        board,
        id,
    )
    .fetch_all(&mut *tx)
    .await?;

    // Room for the copy right after the original.
    if let Some(original) = pages.first() {
        sqlx::query!(
            "UPDATE board_pages SET position = position + 1
             WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND position > $3",
            original.space_id,
            original.parent_id,
            original.position,
        )
        .execute(&mut *tx)
        .await?;
    }

    let mut copies: Vec<(Uuid, Uuid)> = Vec::with_capacity(pages.len());
    for page in &pages {
        let (parent, title, position) = match page.id == id {
            true => (page.parent_id, Page::copy_title(&page.title), page.position + 1),
            false => (
                copies.iter().find(|(old, _)| Some(*old) == page.parent_id).map(|(_, new)| *new),
                page.title.clone(),
                page.position,
            ),
        };
        // `clock_timestamp`, not the default `now()`, which is the same
        // all through a transaction and would lose the siblings' order.
        let copy = sqlx::query_scalar!(
            "INSERT INTO board_pages
                 (board_id, space_id, parent_id, title, body, created_by, updated_by, position, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $6, $7, clock_timestamp(), clock_timestamp())
             RETURNING id",
            board,
            page.space_id,
            parent,
            title,
            page.body,
            by,
            position,
        )
        .fetch_one(&mut *tx)
        .await?;
        record(&mut tx, copy, by, false).await?;
        copies.push((page.id, copy));
    }
    tx.commit().await?;
    Ok(copies.first().map(|(_, copy)| *copy))
}

/// Moves a page, with the pages under it, under `parent` (or to the top of
/// its space), just before page `before` there, or last if that's `None`
/// (or isn't there). False if there's no such page, it (or its space) is in
/// the trash, or `parent` can't take it: not a page in the same space, in
/// the trash, or the page itself or one under it.
pub async fn place(db: &PgPool, board: Uuid, id: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> sqlx::Result<bool> {
    // Moves on one board take turns, so they can't interleave their
    // renumbering or, between them, make a cycle.
    let mut tx = lock_board(db, board).await?;
    let space = sqlx::query_scalar!(
        "SELECT p.space_id FROM board_pages p JOIN spaces s ON s.id = p.space_id
         WHERE p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(space) = space else {
        return Ok(false);
    };
    let fits = sqlx::query_scalar!(
        r#"WITH RECURSIVE sub AS (
               SELECT id FROM board_pages WHERE id = $1
               UNION
               SELECT p.id FROM board_pages p JOIN sub ON p.parent_id = sub.id
           )
           SELECT $2::uuid IS NULL OR (
                  EXISTS (SELECT 1 FROM board_pages WHERE space_id = $3 AND id = $2 AND trashed_at IS NULL)
                  AND $2 NOT IN (SELECT id FROM sub)
              ) AS "fits!""#,
        id,
        parent,
        space,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !fits {
        return Ok(false);
    }

    let mut order = sqlx::query_scalar!(
        "SELECT id FROM board_pages
         WHERE space_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND id <> $3 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        space,
        parent,
        id,
    )
    .fetch_all(&mut *tx)
    .await?;
    insert_before(&mut order, id, |other| Some(*other) == before);

    sqlx::query!(
        "UPDATE board_pages SET parent_id = $2 WHERE id = $1 AND parent_id IS DISTINCT FROM $2",
        id,
        parent,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE board_pages p SET position = o.position::int
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
         WHERE p.space_id = $1 AND p.id = o.id AND p.position <> o.position",
        space,
        &order,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Moves the page, and every page under it, to the trash. False if there's
/// no such page, or it's there already.
pub async fn trash(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    // Pages under it that were trashed before keep their own `trashed_at`,
    // so they stay apart from this one.
    sqlx::query!(
        "WITH RECURSIVE sub AS (
             SELECT id FROM board_pages WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL
             UNION
             SELECT p.id FROM board_pages p JOIN sub ON p.parent_id = sub.id WHERE p.trashed_at IS NULL
         )
         UPDATE board_pages SET trashed_at = now(), trashed_by = $3 WHERE id IN (SELECT id FROM sub)",
        board,
        id,
        by,
    )
    .any(db)
    .await
}

/// What's in the board's trash, most recently trashed first: each page that
/// went in on its own, not the pages that went in with it. Pages in a space
/// that's in the trash come back with the space, so they aren't listed,
/// nor are those in someone else's private space.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedPage>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.space_id, p.title, p.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url,
                  (SELECT count(*) FROM board_pages c
                   WHERE c.board_id = p.board_id AND c.trashed_at = p.trashed_at AND c.id <> p.id) AS "inside!"
           FROM board_pages p
           JOIN spaces s ON s.id = p.space_id
           LEFT JOIN board_pages up ON up.id = p.parent_id
           LEFT JOIN users u ON u.id = p.trashed_by
           WHERE p.board_id = $1 AND p.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND (up.id IS NULL OR up.trashed_at IS DISTINCT FROM p.trashed_at)
             AND space_visible(s.id, s.private_to, s.members_only, $2)
           ORDER BY p.trashed_at DESC, p.id"#,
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
            trashed_at: row.trashed_at,
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            inside: row.inside,
        })
        .collect())
}

/// Takes the page out of the trash, with the pages that went in with it.
/// If the page it was in is still in the trash, it comes back at the top
/// instead. False if there's no such page in the trash.
pub async fn restore(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "WITH RECURSIVE root AS (
             SELECT id, trashed_at FROM board_pages WHERE board_id = $1 AND id = $2 AND trashed_at IS NOT NULL
         ),
         sub AS (
             SELECT id FROM root
             UNION
             SELECT p.id FROM board_pages p JOIN sub ON p.parent_id = sub.id
             WHERE p.trashed_at = (SELECT trashed_at FROM root)
         )
         UPDATE board_pages p
         SET trashed_at = NULL,
             trashed_by = NULL,
             parent_id = CASE
                 WHEN p.id = $2 AND EXISTS (
                     SELECT 1 FROM board_pages up WHERE up.id = p.parent_id AND up.trashed_at IS NOT NULL
                 ) THEN NULL
                 ELSE p.parent_id
             END
         WHERE p.id IN (SELECT id FROM sub)",
        board,
        id,
    )
    .any(db)
    .await
}

// `trash` and `restore` are written out above: they take the pages under
// the page along.
trash_ops! { "board_pages", "id": Uuid;
    /// Deletes the page for good, with every page under it. Only from the
    /// trash: false if there's no such page there.
    delete => pub delete;
}

/// The page's history, newest first; the first is the page as it is now.
/// `None` if there's no such page.
pub async fn history(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Option<Vec<Revision>>> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM board_pages WHERE board_id = $1 AND id = $2) AS "exists!""#,
        board,
        page,
    )
    .fetch_one(db)
    .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query!(
        r#"SELECT r.id, r.title, r.created_at, r.updated_at,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM page_revisions r
           LEFT JOIN users u ON u.id = r.edited_by
           WHERE r.page_id = $1
           ORDER BY r.created_at DESC, r.id DESC"#,
        page,
    )
    .fetch_all(db)
    .await?;
    Ok(Some(
        rows.into_iter()
            .map(|row| Revision {
                id: row.id,
                title: row.title,
                edited_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect(),
    ))
}

/// One revision in full, with what it changed from the one before it.
pub async fn revision(db: &PgPool, board: Uuid, page: Uuid, id: Uuid) -> sqlx::Result<Option<RevisionView>> {
    let Some(row) = sqlx::query!(
        r#"SELECT r.id, r.title, r.body, r.created_at, r.updated_at,
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url,
                  prev.title AS "prev_title?", prev.body AS "prev_body?"
           FROM page_revisions r
           JOIN board_pages p ON p.id = r.page_id
           LEFT JOIN users u ON u.id = r.edited_by
           LEFT JOIN LATERAL (
               SELECT o.title, o.body FROM page_revisions o
               WHERE o.page_id = r.page_id AND (o.created_at, o.id) < (r.created_at, r.id)
               ORDER BY o.created_at DESC, o.id DESC LIMIT 1
           ) prev ON true
           WHERE p.board_id = $1 AND r.page_id = $2 AND r.id = $3"#,
        board,
        page,
        id,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let old_title = row.prev_title.filter(|title| *title != row.title);
    let diff = line_diff(row.prev_body.as_deref().unwrap_or(""), &row.body);
    Ok(Some(RevisionView {
        revision: Revision {
            id: row.id,
            title: row.title,
            edited_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
            created_at: row.created_at,
            updated_at: row.updated_at,
        },
        body: row.body,
        old_title,
        diff,
    }))
}

/// Puts the page back to what revision `id` said, as a new revision by
/// `by`, so nothing after it is lost. False if there's no such revision,
/// or the page (or its space) is in the trash.
pub async fn restore_revision(db: &PgPool, board: Uuid, page: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let restored = sqlx::query!(
        "UPDATE board_pages p SET title = r.title, body = r.body, updated_by = $4
         FROM page_revisions r
         WHERE r.id = $3 AND r.page_id = p.id AND p.board_id = $1 AND p.id = $2 AND p.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = p.space_id AND s.trashed_at IS NULL)",
        board,
        page,
        id,
        by,
    )
    .one(&mut *tx)
    .await?;
    if restored {
        record(&mut tx, page, by, false).await?;
    }
    tx.commit().await?;
    Ok(restored)
}

/// The pages in the same space as `page` that link to it (`[[its
/// title]]`), in no particular order (callers sort them;
/// `wiki::sort_by_reading`). None for an untitled page.
pub async fn linked_from(db: &PgPool, board: Uuid, page: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    let Some(target) = sqlx::query!(
        "SELECT space_id, title FROM board_pages WHERE board_id = $1 AND id = $2",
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
        "SELECT id, space_id, parent_id, title, updated_at, body FROM board_pages
         WHERE space_id = $1 AND id <> $2 AND trashed_at IS NULL AND body LIKE '%[[%'
         ORDER BY position, created_at, id",
        target.space_id,
        page,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| link_targets(&row.body).contains(&key))
        .map(|row| PageSummary {
            id: row.id,
            space_id: row.space_id,
            parent_id: row.parent_id,
            title: row.title,
            updated_at: row.updated_at,
        })
        .collect())
}

/// A page that matched a search, with a bit of its text around the match.
pub struct Found {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub snippet: String,
}

/// Pages on the board whose title or body contains `text` (ignoring case),
/// out of the trash and not in someone else's private space, titles
/// matching first, then the most recently edited.
pub async fn search(db: &PgPool, board: Uuid, viewer: Uuid, text: &str, limit: i64) -> sqlx::Result<Vec<Found>> {
    let pattern = format!("%{}%", like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT p.id, p.space_id, p.title,
                  CASE WHEN strpos(lower(p.body), lower($3)) > 0
                       THEN substr(p.body, greatest(strpos(lower(p.body), lower($3)) - 80, 1), 200)
                       ELSE left(p.body, 200) END AS "snippet!"
           FROM board_pages p JOIN spaces s ON s.id = p.space_id
           WHERE p.board_id = $1 AND p.trashed_at IS NULL AND s.trashed_at IS NULL
             AND (p.title ILIKE $2 OR p.body ILIKE $2)
             AND space_visible(s.id, s.private_to, s.members_only, $5)
           ORDER BY p.title ILIKE $2 DESC, p.updated_at DESC
           LIMIT $4"#,
        board,
        pattern,
        text,
        limit,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| Found { id: row.id, space_id: row.space_id, title: row.title, snippet: row.snippet }).collect())
}

/// `text` with LIKE's wildcards taken literally.
pub fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
