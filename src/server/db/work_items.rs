//! A board's work items, each on one of its todo boards (spaces). Callers
//! check the person is on the board and may do what they ask (see
//! `api::boards::ensure_can`), and that an assignee is on it too; items are
//! found by board and number, so one board's can't be reached through
//! another's. Numbers are per board, across its todo boards.
//!
//! Each state's items on a todo board keep the order they were dragged into
//! (`position`, only compared within one state there). An item that lands
//! in a state any other way (added, its state changed, put back from the
//! trash) goes on top. An item in the trash is left out of the list and
//! can't be changed; it can still be opened, put back or deleted for good.
//! So is one whose todo board is in the trash, until it comes back.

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
            space_id: row.space_id,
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

/// What's on the todo board and not in the trash, each state's in its
/// order (the order across states means nothing).
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<WorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.space_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at, w.trashed_at,
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN users a ON a.id = w.assignee_id
           LEFT JOIN users c ON c.id = w.created_by
           WHERE w.board_id = $1 AND w.space_id = $2 AND w.trashed_at IS NULL
           ORDER BY w.position, w.number DESC"#,
        board,
        space,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| work_item!(row)).collect())
}

/// The item, in the trash or not (`trashed_at` says).
pub async fn find(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Option<WorkItem>> {
    let row = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.space_id, w.number, w.title, w.description,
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

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's, and returns the number. `None` if the space isn't one
/// of the board's todo boards, or is in the trash. `input` is already
/// validated.
pub async fn create(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, input: &WorkItemInput) -> sqlx::Result<Option<i32>> {
    let mut tx = db.begin().await?;
    let todo = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces
                          WHERE id = $2 AND board_id = $1 AND kind = 'todo' AND trashed_at IS NULL) AS "todo!""#,
        board,
        space,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !todo {
        return Ok(None);
    }
    // Locks the board's row until commit, so two at once get different
    // numbers.
    let number = sqlx::query_scalar!(
        "UPDATE boards SET work_item_seq = work_item_seq + 1 WHERE id = $1 RETURNING work_item_seq",
        board,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO work_items
             (board_id, space_id, number, title, description, state, priority, assignee_id, due_on, created_by, position)
         VALUES ($1, $10, $2, $3, $4, $5, $6, $7, $8, $9,
                 (SELECT COALESCE(min(position), 0) - 1 FROM work_items
                  WHERE space_id = $10 AND state = $5 AND trashed_at IS NULL))",
        board,
        number,
        input.title,
        input.description,
        input.state as WorkItemState,
        input.priority as Priority,
        input.assignee_id,
        input.due_on,
        by,
        space,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(number))
}



/// Saves a change to the whole item; a new state puts it on top of that
/// state's. False if there's no such item, or it (or its todo board) is in
/// the trash.
pub async fn update(db: &PgPool, board: Uuid, number: i32, input: &WorkItemInput) -> sqlx::Result<bool> {
    // In SET, `state` is still the old one.
    let result = sqlx::query!(
        "UPDATE work_items w
         SET title = $3, description = $4, state = $5, priority = $6, assignee_id = $7, due_on = $8,
             position = CASE WHEN w.state = $5 THEN w.position ELSE (
                 SELECT COALESCE(min(o.position), 0) - 1 FROM work_items o
                 WHERE o.space_id = w.space_id AND o.state = $5 AND o.trashed_at IS NULL
             ) END
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = w.space_id AND s.trashed_at IS NULL)",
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
/// False if there's no such item, or it (or its todo board) is in the
/// trash.
pub async fn set_state(db: &PgPool, board: Uuid, number: i32, state: WorkItemState) -> sqlx::Result<bool> {
    let mut tx = lock_board(db, board).await?;
    let Some(space) = live_space(&mut tx, board, number).await? else {
        return Ok(false);
    };
    let first = group(&mut tx, space, state, number).await?.first().copied();
    place_in(&mut tx, board, space, number, state, first).await?;
    tx.commit().await?;
    Ok(true)
}

/// Drops an item into `state`'s on its todo board, just before item
/// `before`, or last if that's `None` (or isn't there). False if there's no
/// such item, or it (or its todo board) is in the trash.
pub async fn place(db: &PgPool, board: Uuid, number: i32, state: WorkItemState, before: Option<i32>) -> sqlx::Result<bool> {
    let mut tx = lock_board(db, board).await?;
    let Some(space) = live_space(&mut tx, board, number).await? else {
        return Ok(false);
    };
    place_in(&mut tx, board, space, number, state, before).await?;
    tx.commit().await?;
    Ok(true)
}

/// The todo board the item is on, if it can be changed: out of the trash,
/// on a todo board that is too.
async fn live_space(tx: &mut Transaction<'_, Postgres>, board: Uuid, number: i32) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "SELECT w.space_id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
    )
    .fetch_optional(&mut **tx)
    .await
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

/// The numbers of `state`'s items on todo board `space` in order, but for
/// `except`.
async fn group(tx: &mut Transaction<'_, Postgres>, space: Uuid, state: WorkItemState, except: i32) -> sqlx::Result<Vec<i32>> {
    sqlx::query_scalar!(
        "SELECT number FROM work_items
         WHERE space_id = $1 AND state = $2 AND number <> $3 AND trashed_at IS NULL
         ORDER BY position, number DESC",
        space,
        state as WorkItemState,
        except,
    )
    .fetch_all(&mut **tx)
    .await
}

/// `place`, inside a transaction that holds the board (`lock_board`), for
/// an item `live_space` found on `space`.
async fn place_in(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    number: i32,
    state: WorkItemState,
    before: Option<i32>,
) -> sqlx::Result<()> {
    let mut order = group(tx, space, state, number).await?;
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
    Ok(())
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

/// What's in the board's trash, most recently trashed first. Items on a
/// todo board in the trash come back with it, so they aren't listed, nor
/// are those on someone else's private todo board.
pub async fn trashed(db: &PgPool, board: Uuid, viewer: Uuid) -> sqlx::Result<Vec<TrashedWorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.number, w.space_id, w.title, w.state AS "state: WorkItemState", w.trashed_at AS "trashed_at!",
                  u.id AS "u_id?", u.username AS "u_username?", u.avatar_url AS u_avatar_url
           FROM work_items w
           JOIN spaces s ON s.id = w.space_id
           LEFT JOIN users u ON u.id = w.trashed_by
           WHERE w.board_id = $1 AND w.trashed_at IS NOT NULL AND s.trashed_at IS NULL
             AND (s.private_to IS NULL OR s.private_to = $2)
           ORDER BY w.trashed_at DESC, w.number DESC"#,
        board,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedWorkItem {
            number: row.number,
            space_id: row.space_id,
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
                         WHERE o.space_id = w.space_id AND o.state = w.state AND o.trashed_at IS NULL)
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

/// Work items on the board whose title or description contains `text`
/// (ignoring case), out of the trash and not on someone else's private
/// todo board, by number, newest first.
pub async fn search(db: &PgPool, board: Uuid, viewer: Uuid, text: &str, limit: i64) -> sqlx::Result<Vec<(i32, String, WorkItemState)>> {
    let pattern = format!("%{}%", super::pages::like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT w.number, w.title, w.state AS "state: WorkItemState"
           FROM work_items w JOIN spaces s ON s.id = w.space_id
           WHERE w.board_id = $1 AND w.trashed_at IS NULL AND s.trashed_at IS NULL
             AND (w.title ILIKE $2 OR w.description ILIKE $2)
             AND (s.private_to IS NULL OR s.private_to = $4)
           ORDER BY w.number DESC
           LIMIT $3"#,
        board,
        pattern,
        limit,
        viewer,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.number, row.title, row.state)).collect())
}
