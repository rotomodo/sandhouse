//! A board's work items. Callers check the person is on the board (see
//! `api::boards::ensure_member`), and that an assignee is too; items are
//! found by board and number, so one board's can't be reached through
//! another's.

use sqlx::{PgPool, types::Uuid};

use crate::models::{
    user::PublicUser,
    work_item::{Priority, WorkItem, WorkItemInput, WorkItemState},
};

/// Builds a `WorkItem` from a row of the item's columns plus its assignee's
/// and creator's (`a_*`, `c_*`, all nullable). Each `query!` has its own row
/// type, hence a macro.
macro_rules! work_item {
    ($row:expr) => {{
        let row = $row;
        WorkItem {
            id: row.id,
            board_id: row.board_id,
            number: row.number,
            title: row.title,
            description: row.description,
            state: row.state,
            priority: row.priority,
            assignee: row.a_id.map(|id| PublicUser { id, username: row.a_username, avatar_url: row.a_avatar_url }),
            due_on: row.due_on,
            created_by: row.c_id.map(|id| PublicUser { id, username: row.c_username, avatar_url: row.c_avatar_url }),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }};
}

/// Newest first.
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<WorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at,
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN users a ON a.id = w.assignee_id
           LEFT JOIN users c ON c.id = w.created_by
           WHERE w.board_id = $1
           ORDER BY w.number DESC"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| work_item!(row)).collect())
}

pub async fn find(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Option<WorkItem>> {
    let row = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at,
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN users a ON a.id = w.assignee_id
           LEFT JOIN users c ON c.id = w.created_by
           WHERE w.board_id = $1 AND w.number = $2"#,
        board,
        number,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(|row| work_item!(row)))
}

/// Adds an item with the board's next number, and returns the number.
/// `input` is already validated.
pub async fn create(db: &PgPool, board: Uuid, by: Uuid, input: &WorkItemInput) -> sqlx::Result<i32> {
    let mut tx = db.begin().await?;
    // Locks the board's row until commit, so two at once get different
    // numbers.
    let number = sqlx::query_scalar!(
        "UPDATE boards SET work_item_seq = work_item_seq + 1 WHERE id = $1 RETURNING work_item_seq",
        board,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO work_items (board_id, number, title, description, state, priority, assignee_id, due_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        board,
        number,
        input.title,
        input.description,
        input.state as WorkItemState,
        input.priority as Priority,
        input.assignee_id,
        input.due_on,
        by,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(number)
}

/// Saves a change to the whole item. False if there's no such item.
pub async fn update(db: &PgPool, board: Uuid, number: i32, input: &WorkItemInput) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE work_items
         SET title = $3, description = $4, state = $5, priority = $6, assignee_id = $7, due_on = $8
         WHERE board_id = $1 AND number = $2",
        board,
        number,
        input.title,
        input.description,
        input.state as WorkItemState,
        input.priority as Priority,
        input.assignee_id,
        input.due_on,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Moves an item to another state, as dragging it across the kanban does.
/// False if there's no such item.
pub async fn set_state(db: &PgPool, board: Uuid, number: i32, state: WorkItemState) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE work_items SET state = $3 WHERE board_id = $1 AND number = $2",
        board,
        number,
        state as WorkItemState,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// False if there's no such item. Its number isn't handed out again.
pub async fn delete(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<bool> {
    let result = sqlx::query!("DELETE FROM work_items WHERE board_id = $1 AND number = $2", board, number)
        .execute(db)
        .await?;
    Ok(result.rows_affected() == 1)
}
