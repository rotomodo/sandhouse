//! A todo board's cycles (sprints, `models::work_item::Cycle`). Found by
//! board and id, so one board's can't be reached through another's;
//! callers check the person may edit the todo board they're on. Items are
//! put in one with `WorkItemChange::Cycle` (`db::work_items::change`).

use sqlx::{PgPool, types::Uuid};

use super::Affects;
use models::work_item::{Cycle, CycleInput};

/// The todo board's cycles, earliest first, with how many items each has
/// (out of the trash) and how many of those are closed.
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<Cycle>> {
    sqlx::query_as!(
        Cycle,
        r#"SELECT c.id, c.space_id, c.name, c.starts_on, c.ends_on,
                  count(w.id)::int AS "items!",
                  (count(w.id) FILTER (WHERE w.state IN ('done', 'cancelled')))::int AS "closed!"
           FROM work_item_cycles c
           LEFT JOIN work_items w ON w.cycle_id = c.id AND w.trashed_at IS NULL
           WHERE c.board_id = $1 AND c.space_id = $2
           GROUP BY c.id
           ORDER BY c.starts_on, c.created_at"#,
        board,
        space,
    )
    .fetch_all(db)
    .await
}

/// The todo board a cycle is on, if it's one of the board's.
pub async fn space_of(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT space_id FROM work_item_cycles WHERE board_id = $1 AND id = $2", board, id)
        .fetch_optional(db)
        .await
}

/// What adding a cycle came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Added(Uuid),
    /// The space isn't one of the board's todo boards, or it's in the trash.
    NoSpace,
    /// It has `CycleInput::MAX_PER_SPACE` already.
    Full,
}

/// Adds a cycle to todo board `space`; `input` is already checked.
pub async fn create(db: &PgPool, board: Uuid, space: Uuid, by: Uuid, input: &CycleInput) -> sqlx::Result<Added> {
    let mut tx = db.begin().await?;
    // Locks the space's row, so two at once can't both take the last place.
    let todo = sqlx::query_scalar!(
        "SELECT id FROM spaces WHERE id = $2 AND board_id = $1 AND kind = 'todo' AND trashed_at IS NULL FOR UPDATE",
        board,
        space,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if todo.is_none() {
        return Ok(Added::NoSpace);
    }
    let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM work_item_cycles WHERE space_id = $1"#, space)
        .fetch_one(&mut *tx)
        .await?;
    if n as usize >= CycleInput::MAX_PER_SPACE {
        return Ok(Added::Full);
    }
    let id = sqlx::query_scalar!(
        "INSERT INTO work_item_cycles (board_id, space_id, name, starts_on, ends_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        board,
        space,
        input.name,
        input.starts_on,
        input.ends_on,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Added::Added(id))
}

/// Renames a cycle or changes its dates. False if there's no such cycle on
/// the board, or its todo board is in the trash.
pub async fn update(db: &PgPool, board: Uuid, id: Uuid, input: &CycleInput) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE work_item_cycles c SET name = $3, starts_on = $4, ends_on = $5
         FROM spaces s
         WHERE c.board_id = $1 AND c.id = $2 AND s.id = c.space_id AND s.trashed_at IS NULL",
        board,
        id,
        input.name,
        input.starts_on,
        input.ends_on,
    )
    .one(db)
    .await
}

/// Deletes a cycle; its items stay, out of any cycle. False if there's no
/// such cycle on the board, or its todo board is in the trash.
pub async fn delete(db: &PgPool, board: Uuid, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM work_item_cycles c USING spaces s
         WHERE c.board_id = $1 AND c.id = $2 AND s.id = c.space_id AND s.trashed_at IS NULL",
        board,
        id,
    )
    .one(db)
    .await
}
