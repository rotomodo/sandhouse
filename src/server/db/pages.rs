//! A board's pages. Callers check the person is on the board (see
//! `api::boards::ensure_member`); pages are found by board and id, so one
//! board's can't be reached through another's, and a page can only sit
//! under a page on its own board.

use sqlx::{PgPool, types::Uuid};

use crate::models::{
    page::{Page, PageSummary},
    user::PublicUser,
};

/// Every page on the board, oldest first; the tree is built from
/// `parent_id`.
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<PageSummary>> {
    sqlx::query_as!(
        PageSummary,
        "SELECT id, parent_id, title, updated_at FROM board_pages WHERE board_id = $1 ORDER BY created_at, id",
        board,
    )
    .fetch_all(db)
    .await
}

pub async fn find(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Page>> {
    let row = sqlx::query!(
        r#"SELECT p.id, p.board_id, p.parent_id, p.title, p.body, p.created_at, p.updated_at,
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
    }))
}

/// Adds a page, under `parent` if given, and returns its id. `None` if the
/// parent isn't a page on this board. `title` is already validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    parent: Option<Uuid>,
    by: Uuid,
    title: &str,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "INSERT INTO board_pages (board_id, parent_id, title, created_by, updated_by)
         SELECT $1, $2, $3, $4, $4
         WHERE $2::uuid IS NULL OR EXISTS (SELECT 1 FROM board_pages WHERE id = $2 AND board_id = $1)
         RETURNING id",
        board,
        parent,
        title,
        by,
    )
    .fetch_optional(db)
    .await
}

/// Saves the title and body. False if there's no such page. Already
/// validated; the last save wins.
pub async fn save(db: &PgPool, board: Uuid, id: Uuid, by: Uuid, title: &str, body: &str) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE board_pages SET title = $3, body = $4, updated_by = $5 WHERE board_id = $1 AND id = $2",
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

/// Deletes the page and every page under it. False if there's no such
/// page.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!("DELETE FROM board_pages WHERE board_id = $1 AND id = $2", board, id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
