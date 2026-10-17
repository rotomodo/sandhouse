//! A board's work items. Callers check the person is on the board (see
//! `api::boards::ensure_member`), and that an assignee is too; items are
//! found by board and number, so one board's can't be reached through
//! another's.
//!
//! Each state's items keep the order they were dragged into (`position`,
//! only compared within one state). An item that lands in a state any
//! other way (added, its state changed, put back from the trash) goes on
//! top. An item in the trash is left out of the list and can't be changed;
//! it can still be opened, put back or deleted for good.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use crate::models::{
    order::insert_before,
    user::PublicUser,
    work_item::{Priority, TrashedWorkItem, WorkItem, WorkItemInput, WorkItemState},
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
            trashed_at: row.trashed_at,
        }
    }};
}

/// What's not in the trash, each state's in its order (the order across
/// states means nothing).
pub async fn list(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<WorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at, w.trashed_at,
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN users a ON a.id = w.assignee_id
           LEFT JOIN users c ON c.id = w.created_by
           WHERE w.board_id = $1 AND w.trashed_at IS NULL
           ORDER BY w.position, w.number DESC"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| work_item!(row)).collect())
}

/// The item, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Option<WorkItem>> {
    let row = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at, w.trashed_at,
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

/// Adds an item with the board's next number, on top of its state's, and
/// returns the number. `input` is already validated.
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
        "INSERT INTO work_items (board_id, number, title, description, state, priority, assignee_id, due_on, created_by, position)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9,
                 (SELECT COALESCE(min(position), 0) - 1 FROM work_items
                  WHERE board_id = $1 AND state = $5 AND trashed_at IS NULL))",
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

/// Saves a change to the whole item; a new state puts it on top of that
/// state's. False if there's no such item, or it's in the trash.
pub async fn update(db: &PgPool, board: Uuid, number: i32, input: &WorkItemInput) -> sqlx::Result<bool> {
    // In SET, `state` is still the old one.
    let result = sqlx::query!(
        "UPDATE work_items
         SET title = $3, description = $4, state = $5, priority = $6, assignee_id = $7, due_on = $8,
             position = CASE WHEN state = $5 THEN position ELSE (
                 SELECT COALESCE(min(o.position), 0) - 1 FROM work_items o
                 WHERE o.board_id = $1 AND o.state = $5 AND o.trashed_at IS NULL
             ) END
         WHERE board_id = $1 AND number = $2 AND trashed_at IS NULL",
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

/// Moves an item to the top of another state's, as its state menu does.
/// False if there's no such item, or it's in the trash.
pub async fn set_state(db: &PgPool, board: Uuid, number: i32, state: WorkItemState) -> sqlx::Result<bool> {
    let mut tx = lock_board(db, board).await?;
    let first = group(&mut tx, board, state, number).await?.first().copied();
    let placed = place_in(&mut tx, board, number, state, first).await?;
    tx.commit().await?;
    Ok(placed)
}

/// Drops an item into `state`'s, just before item `before`, or last if
/// that's `None` (or isn't there). False if there's no such item, or it's
/// in the trash.
pub async fn place(db: &PgPool, board: Uuid, number: i32, state: WorkItemState, before: Option<i32>) -> sqlx::Result<bool> {
    let mut tx = lock_board(db, board).await?;
    let placed = place_in(&mut tx, board, number, state, before).await?;
    tx.commit().await?;
    Ok(placed)
}

/// Starts a transaction holding the board's row, so moves on one board take
/// turns and can't interleave their renumbering.
async fn lock_board(db: &PgPool, board: Uuid) -> sqlx::Result<Transaction<'static, Postgres>> {
    let mut tx = db.begin().await?;
    sqlx::query!("SELECT id FROM boards WHERE id = $1 FOR NO KEY UPDATE", board)
        .fetch_optional(&mut *tx)
        .await?;
    Ok(tx)
}

/// The numbers of `state`'s items in order, but for `except`.
async fn group(tx: &mut Transaction<'_, Postgres>, board: Uuid, state: WorkItemState, except: i32) -> sqlx::Result<Vec<i32>> {
    sqlx::query_scalar!(
        "SELECT number FROM work_items
         WHERE board_id = $1 AND state = $2 AND number <> $3 AND trashed_at IS NULL
         ORDER BY position, number DESC",
        board,
        state as WorkItemState,
        except,
    )
    .fetch_all(&mut **tx)
    .await
}

/// `place`, inside a transaction that holds the board (`lock_board`).
async fn place_in(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    number: i32,
    state: WorkItemState,
    before: Option<i32>,
) -> sqlx::Result<bool> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM work_items WHERE board_id = $1 AND number = $2 AND trashed_at IS NULL) AS "exists!""#,
        board,
        number,
    )
    .fetch_one(&mut **tx)
    .await?;
    if !exists {
        return Ok(false);
    }
    let mut order = group(tx, board, state, number).await?;
    insert_before(&mut order, number, |other| Some(*other) == before);

    // Only a new state is a change to the item (see its updated_at trigger);
    // its place isn't.
    sqlx::query!(
        "UPDATE work_items SET state = $3 WHERE board_id = $1 AND number = $2 AND state <> $3",
        board,
        number,
        state as WorkItemState,
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE work_items w SET position = o.position::int
         FROM unnest($2::int[]) WITH ORDINALITY AS o (number, position)
         WHERE w.board_id = $1 AND w.number = o.number AND w.position <> o.position",
        board,
        &order,
    )
    .execute(&mut **tx)
    .await?;
    Ok(true)
}

/// Moves an item to the trash. False if there's no such item, or it's
/// there already.
pub async fn trash(db: &PgPool, board: Uuid, number: i32, by: Uuid) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE work_items SET trashed_at = now(), trashed_by = $3
         WHERE board_id = $1 AND number = $2 AND trashed_at IS NULL",
        board,
        number,
        by,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// What's in the board's trash, most recently trashed first.
pub async fn trashed(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<TrashedWorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.number, w.title, w.state AS "state: WorkItemState", w.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM work_items w
           LEFT JOIN users u ON u.id = w.trashed_by
           WHERE w.board_id = $1 AND w.trashed_at IS NOT NULL
           ORDER BY w.trashed_at DESC, w.number DESC"#,
        board,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedWorkItem {
            number: row.number,
            title: row.title,
            state: row.state,
            trashed_at: row.trashed_at,
            trashed_by: row.u_id.map(|id| PublicUser { id, username: row.u_username, avatar_url: row.u_avatar_url }),
        })
        .collect())
}

/// Takes an item out of the trash, on top of its state's. False if there's
/// no such item in the trash.
pub async fn restore(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "UPDATE work_items w
         SET trashed_at = NULL, trashed_by = NULL,
             position = (SELECT COALESCE(min(o.position), 0) - 1 FROM work_items o
                         WHERE o.board_id = w.board_id AND o.state = w.state AND o.trashed_at IS NULL)
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NOT NULL",
        board,
        number,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Deletes an item for good. Only from the trash: false if there's no such
/// item there. Its number isn't handed out again.
pub async fn delete(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<bool> {
    let result = sqlx::query!(
        "DELETE FROM work_items WHERE board_id = $1 AND number = $2 AND trashed_at IS NOT NULL",
        board,
        number,
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
