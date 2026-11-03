//! A work item's sub-items: its checklist (`models::work_item::SubItem`).
//! Found through their item, by board and number, so one board's can't be
//! reached through another's; callers check the person may edit the item
//! (and, moving one, the item it goes to).
//!
//! Like their item, they can't be changed while it (or its todo board) is
//! in the trash. Each item's are in the order they were put in (`position`,
//! only compared within one item's): new ones and ones moved in from
//! another item go last.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use models::{
    order::insert_before,
    work_item::{SubItem, SubItemChange, WorkItemInput, WorkItemState},
};
use super::{Affects, work_items};

/// What adding or moving a sub-item came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Done(T),
    /// No such item (or sub-item), or it's in the trash.
    Gone,
    /// The item it would go on has `SubItem::MAX_PER_ITEM` already.
    Full,
}

/// The item's sub-items in order, in the trash or not.
pub async fn list(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<SubItem>> {
    sqlx::query_as!(
        SubItem,
        "SELECT t.id, t.title, t.done FROM work_item_subitems t
         JOIN work_items w ON w.id = t.work_item_id
         WHERE w.board_id = $1 AND w.number = $2
         ORDER BY t.position, t.created_at",
        board,
        number,
    )
    .fetch_all(db)
    .await
}

/// The item's id, locked until the transaction ends, if it can be changed:
/// out of the trash, on a todo board that is too.
async fn lock_live(tx: &mut Transaction<'_, Postgres>, board: Uuid, number: i32) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "SELECT w.id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR UPDATE OF w",
        board,
        number,
    )
    .fetch_optional(&mut **tx)
    .await
}

async fn count(tx: &mut Transaction<'_, Postgres>, item: Uuid) -> sqlx::Result<usize> {
    let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM work_item_subitems WHERE work_item_id = $1"#, item)
        .fetch_one(&mut **tx)
        .await?;
    Ok(n as usize)
}

/// Adds a sub-item to the end of the item's. `title` is already trimmed
/// and checked.
pub async fn add(db: &PgPool, board: Uuid, number: i32, by: Uuid, title: &str) -> sqlx::Result<Outcome<SubItem>> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    if count(&mut tx, item).await? >= SubItem::MAX_PER_ITEM {
        return Ok(Outcome::Full);
    }
    let added = sqlx::query_as!(
        SubItem,
        "INSERT INTO work_item_subitems (work_item_id, title, created_by, position)
         VALUES ($1, $2, $3, (SELECT COALESCE(max(position), 0) + 1 FROM work_item_subitems WHERE work_item_id = $1))
         RETURNING id, title, done",
        item,
        title,
        by,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Outcome::Done(added))
}

/// Changes a sub-item's title or ticks it; `change` is already checked.
/// False if there's no such sub-item on the item, or it's in the trash.
pub async fn change(db: &PgPool, board: Uuid, number: i32, id: Uuid, change: &SubItemChange) -> sqlx::Result<bool> {
    let (title, done) = match change {
        SubItemChange::Title(title) => (Some(title.as_str()), None),
        SubItemChange::Done(done) => (None, Some(*done)),
    };
    sqlx::query!(
        "UPDATE work_item_subitems t SET title = COALESCE($4, t.title), done = COALESCE($5, t.done)
         FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE t.id = $3 AND t.work_item_id = w.id AND w.board_id = $1 AND w.number = $2
           AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
        id,
        title,
        done,
    )
    .one(db)
    .await
}

/// Puts a sub-item just before sub-item `before` among the item's, or last
/// if that's `None` (or isn't there). False if there's no such sub-item on
/// the item, or it's in the trash.
pub async fn place(db: &PgPool, board: Uuid, number: i32, id: Uuid, before: Option<Uuid>) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(false);
    };
    let mut order = sqlx::query_scalar!(
        "SELECT id FROM work_item_subitems WHERE work_item_id = $1 ORDER BY position, created_at",
        item,
    )
    .fetch_all(&mut *tx)
    .await?;
    let Some(at) = order.iter().position(|other| *other == id) else {
        return Ok(false);
    };
    order.remove(at);
    insert_before(&mut order, id, |other| Some(*other) == before);
    sqlx::query!(
        "UPDATE work_item_subitems t SET position = o.position::int
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
         WHERE t.work_item_id = $1 AND t.id = o.id AND t.position <> o.position",
        item,
        &order,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Moves a sub-item from item `number` to the end of item `to`'s, on the
/// same board, ticked or not as it was.
pub async fn move_to(db: &PgPool, board: Uuid, number: i32, id: Uuid, to: i32) -> sqlx::Result<Outcome<()>> {
    if to == number {
        return Ok(Outcome::Done(()));
    }
    let mut tx = db.begin().await?;
    // Both locked, the lower number first, so two moves the other way
    // round can't each wait on the other.
    let (first, second) = if number < to { (number, to) } else { (to, number) };
    let (Some(a), Some(b)) = (lock_live(&mut tx, board, first).await?, lock_live(&mut tx, board, second).await?) else {
        return Ok(Outcome::Gone);
    };
    let (from_item, to_item) = if number < to { (a, b) } else { (b, a) };
    if count(&mut tx, to_item).await? >= SubItem::MAX_PER_ITEM {
        return Ok(Outcome::Full);
    }
    let moved = sqlx::query!(
        "UPDATE work_item_subitems
         SET work_item_id = $2,
             position = (SELECT COALESCE(max(position), 0) + 1 FROM work_item_subitems WHERE work_item_id = $2)
         WHERE id = $3 AND work_item_id = $1",
        from_item,
        to_item,
        id,
    )
    .one(&mut *tx)
    .await?;
    if !moved {
        return Ok(Outcome::Gone);
    }
    tx.commit().await?;
    Ok(Outcome::Done(()))
}

/// Makes a sub-item a work item of its own: added to the same todo board
/// with its title, in Todo (or Done, if it was ticked), in the same cycle
/// as the item it was on, and gone from that item's checklist. Returns the
/// new item's number.
pub async fn promote(db: &PgPool, board: Uuid, number: i32, id: Uuid, by: Uuid) -> sqlx::Result<Outcome<i32>> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    let Some(row) = sqlx::query!(
        "DELETE FROM work_item_subitems t USING work_items w
         WHERE t.id = $2 AND t.work_item_id = $1 AND w.id = t.work_item_id
         RETURNING t.title, t.done, w.space_id, w.cycle_id",
        item,
        id,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Outcome::Gone);
    };
    let state = if row.done { WorkItemState::Done } else { WorkItemState::Todo };
    let input = WorkItemInput::new(row.title, state);
    let Some(created) = work_items::create_in(&mut tx, board, row.space_id, by, &input, row.cycle_id).await? else {
        return Ok(Outcome::Gone);
    };
    tx.commit().await?;
    Ok(Outcome::Done(created))
}

/// Deletes a sub-item. False if there's no such sub-item on the item, or
/// it's in the trash.
pub async fn delete(db: &PgPool, board: Uuid, number: i32, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM work_item_subitems t USING work_items w, spaces s
         WHERE t.id = $3 AND t.work_item_id = w.id AND s.id = w.space_id
           AND w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
        id,
    )
    .one(db)
    .await
}
