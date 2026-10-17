//! A board's pages. Callers check the person is on the board (see
//! `api::boards::ensure_member`); pages are found by board and id, so one
//! board's can't be reached through another's, and a page can only sit
//! under a page on its own board.
//!
//! A page in the trash is out of the tree, with every page under it, and
//! can't be edited; it can still be opened, put back or deleted for good.
//! Pages trashed together share a `trashed_at`, which is how `restore`
//! knows what to bring back with one.
//!
//! Pages beside each other (under the same parent) keep the order they were
//! dragged into (`position`); a new one goes last, and a copy right after
//! its original.

use sqlx::{PgPool, types::Uuid};

use crate::models::{
    order::insert_before,
    page::{Page, PageSummary, TrashedPage},
    user::PublicUser,
};

/// Every page on the board but those in the trash, each page's children in
/// their order; the tree is built from `parent_id`.
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    sqlx::query_as!(
        PageSummary,
        "SELECT id, parent_id, title, updated_at FROM board_pages
         WHERE board_id = $1 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        board,
    )
    .fetch_all(db)
    .await
}

pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Page>> {
    let row = sqlx::query!(
        r#"SELECT p.id, p.board_id, p.parent_id, p.title, p.body, p.created_at, p.updated_at, p.trashed_at,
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
        parent_id: row.parent_id,
        title: row.title,
        body: row.body,
        created_by: row.c_id.map(|id| PublicUser { id, username: row.c_username, avatar_url: row.c_avatar_url }),
        updated_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
        created_at: row.created_at,
        updated_at: row.updated_at,
        trashed_at: row.trashed_at,
    }))
}

/// Adds a page, under `parent` if given and after the pages already there,
/// and returns its id. `None` if the parent isn't a page on this board, or
/// is in the trash. `title` is already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    parent: Option<Uuid>,
    by: Uuid,
    title: &str,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO board_pages (board_id, parent_id, title, created_by, updated_by, position)
         SELECT $1, $2, $3, $4, $4,
                (SELECT COALESCE(max(position), -1) + 1 FROM board_pages
                 WHERE board_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND trashed_at IS NULL)
         WHERE $2::uuid IS NULL
            OR EXISTS (SELECT 1 FROM board_pages WHERE id = $2 AND board_id = $1 AND trashed_at IS NULL)
         RETURNING id",
        board,
        parent,
        title,
        by,
    )
    .fetch_optional(db)
    .await
}

/// Saves the title and body. False if there's no such page, or it's in
/// the trash. Already validated; the last save wins.
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str, body: &str) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE board_pages SET title = $3, body = $4, updated_by = $5
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL",
        board,
        id,
        title,
        body,
        by,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Gives the page a new title, leaving its body be. False if there's no
/// such page, or it's in the trash. Already validated.
pub async fn rename(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE board_pages SET title = $3, updated_by = $4
         WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL",
        board,
        id,
        title,
        by,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Copies the page, and every page under it, right after it; the copy's
/// title says it's one (`Page::copy_title`). Returns the copy's id, or `None` if
/// there's no such page or it's in the trash.
pub async fn duplicate(db: &PgPool, board: Uuid, id: Uuid, by: Uuid) -> sqlx::Result<Option<Uuid>> {
    let mut tx = db.begin().await?;
    // Parents before their children, and siblings oldest first, so the
    // copies come out in the same order. `UNION ALL` with a depth cap, in
    // case of a cycle.
    let pages = sqlx::query!(
        r#"WITH RECURSIVE sub AS (
               SELECT id, parent_id, title, body, position, created_at, 0 AS depth
               FROM board_pages WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL
               UNION ALL
               SELECT p.id, p.parent_id, p.title, p.body, p.position, p.created_at, sub.depth + 1
               FROM board_pages p JOIN sub ON p.parent_id = sub.id
               WHERE p.trashed_at IS NULL AND sub.depth < 100
           )
           SELECT id AS "id!", parent_id, title AS "title!", body AS "body!", position AS "position!"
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
             WHERE board_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND position > $3",
            board,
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
            "INSERT INTO board_pages (board_id, parent_id, title, body, created_by, updated_by, position, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $5, $6, clock_timestamp(), clock_timestamp())
             RETURNING id",
            board,
            parent,
            title,
            page.body,
            by,
            position,
        )
        .fetch_one(&mut *tx)
        .await?;
        copies.push((page.id, copy));
    }
    tx.commit().await?;
    Ok(copies.first().map(|(_, copy)| *copy))
}

/// Moves a page, with the pages under it, under `parent` (or to the top),
/// just before page `before` there, or last if that's `None` (or isn't
/// there). False if there's no such page, it's in the trash, or `parent`
/// can't take it: not a page on this board, in the trash, or the page
/// itself or one under it.
pub async fn place(db: &PgPool, board: Uuid, id: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    // Moves on one board take turns, so they can't interleave their
    // renumbering or, between them, make a cycle.
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board)
        .fetch_optional(&mut *tx)
        .await?;
    let fits = sqlx::query_scalar!(
        r#"WITH RECURSIVE sub AS (
               SELECT id FROM board_pages WHERE board_id = $1 AND id = $2 AND trashed_at IS NULL
               UNION
               SELECT p.id FROM board_pages p JOIN sub ON p.parent_id = sub.id
           )
           SELECT EXISTS (SELECT 1 FROM sub)
              AND ($3::uuid IS NULL OR (
                  EXISTS (SELECT 1 FROM board_pages WHERE board_id = $1 AND id = $3 AND trashed_at IS NULL)
                  AND $3 NOT IN (SELECT id FROM sub)
              )) AS "fits!""#,
        board,
        id,
        parent,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !fits {
        return Ok(false);
    }

    let mut order = sqlx::query_scalar!(
        "SELECT id FROM board_pages
         WHERE board_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND id <> $3 AND trashed_at IS NULL
         ORDER BY position, created_at, id",
        board,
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
         WHERE p.board_id = $1 AND p.id = o.id AND p.position <> o.position",
        board,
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
    let result = sqlx::query!(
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
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// What's in the board's trash, most recently trashed first: each page that
/// went in on its own, not the pages that went in with it.
pub async fn trashed(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<TrashedPage>> {
    let rows = sqlx::query!(
        r#"SELECT p.id, p.title, p.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url,
                  (SELECT count(*) FROM board_pages c
                   WHERE c.board_id = p.board_id AND c.trashed_at = p.trashed_at AND c.id <> p.id) AS "inside!"
           FROM board_pages p
           LEFT JOIN board_pages up ON up.id = p.parent_id
           LEFT JOIN users u ON u.id = p.trashed_by
           WHERE p.board_id = $1 AND p.trashed_at IS NOT NULL
             AND (up.id IS NULL OR up.trashed_at IS DISTINCT FROM p.trashed_at)
           ORDER BY p.trashed_at DESC, p.id"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedPage {
            id: row.id,
            title: row.title,
            trashed_at: row.trashed_at,
            trashed_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
            inside: row.inside,
        })
        .collect())
}

/// Takes the page out of the trash, with the pages that went in with it.
/// If the page it was in is still in the trash, it comes back at the top
/// instead. False if there's no such page in the trash.
pub async fn restore(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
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
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Deletes the page for good, with every page under it. Only from the
/// trash: false if there's no such page there.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM board_pages WHERE board_id = $1 AND id = $2 AND trashed_at IS NOT NULL",
        board,
        id,
    )
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
