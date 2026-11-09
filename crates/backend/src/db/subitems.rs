//! A work item's checklists and their sub-items
//! (`models::work_item::{Checklist, SubItem}`). Found through their item,
//! by board and number, so one board's can't be reached through another's;
//! callers check the person may edit the item (and, moving one, the item
//! it goes to).
//!
//! Like their item, they can't be changed while it (or its todo board) is
//! in the trash. An item's checklists are in the order they were added,
//! and each checklist's sub-items in the order they were put in
//! (`position`, only compared within one checklist's): new ones and ones
//! moved in go last. A sub-item added or moved in without a checklist
//! named goes in the item's last one, made ("Checklist") if it has none.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use super::{Affects, work_items};
use models::{
    order::insert_before,
    work_item::{Checklist, SubItem, SubItemChange, WorkItemInput, WorkItemState},
};

/// What adding or moving a sub-item or checklist came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Done(T),
    /// No such item (or sub-item, or checklist), or it's in the trash.
    Gone,
    /// The item it would go on has as many as it can have already
    /// (`SubItem::MAX_PER_ITEM`, `Checklist::MAX_PER_ITEM`).
    Full,
}

/// The item's sub-items in order, every checklist's, in the trash or not.
pub async fn list(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<SubItem>> {
    Ok(checklists(db, board, number).await?.into_iter().flat_map(|list| list.items).collect())
}

/// The item's checklists in order, each with its sub-items, in the trash
/// or not.
pub async fn checklists(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<Checklist>> {
    let lists = sqlx::query!(
        "SELECT c.id, c.title FROM work_item_checklists c
         JOIN work_items w ON w.id = c.work_item_id
         WHERE w.board_id = $1 AND w.number = $2
         ORDER BY c.position, c.created_at",
        board,
        number,
    )
    .fetch_all(db)
    .await?;
    let items = sqlx::query!(
        "SELECT t.id, t.title, t.done, t.checklist_id FROM work_item_subitems t
         JOIN work_items w ON w.id = t.work_item_id
         WHERE w.board_id = $1 AND w.number = $2
         ORDER BY t.position, t.created_at",
        board,
        number,
    )
    .fetch_all(db)
    .await?;
    Ok(lists
        .into_iter()
        .map(|list| Checklist {
            id: list.id,
            title: list.title,
            items: items
                .iter()
                .filter(|item| item.checklist_id == list.id)
                .map(|item| SubItem { id: item.id, title: item.title.clone(), done: item.done })
                .collect(),
        })
        .collect())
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

/// Whether `checklist` is one of `item`'s.
async fn is_on(tx: &mut Transaction<'_, Postgres>, item: Uuid, checklist: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM work_item_checklists WHERE id = $1 AND work_item_id = $2) AS "on!""#,
        checklist,
        item,
    )
    .fetch_one(&mut **tx)
    .await
}

/// `item`'s last checklist, made (`Checklist::DEFAULT_TITLE`) if it has
/// none: where a sub-item goes when none is named.
async fn last_or_new(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    item: Uuid,
    by: Option<Uuid>,
) -> sqlx::Result<Uuid> {
    let last = sqlx::query_scalar!(
        "SELECT id FROM work_item_checklists WHERE work_item_id = $1 ORDER BY position DESC, created_at DESC LIMIT 1",
        item,
    )
    .fetch_optional(&mut **tx)
    .await?;
    match last {
        Some(id) => Ok(id),
        None => insert_checklist(tx, board, item, by, Checklist::DEFAULT_TITLE).await,
    }
}

/// Adds a checklist to the end of `item`'s.
async fn insert_checklist(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    item: Uuid,
    by: Option<Uuid>,
    title: &str,
) -> sqlx::Result<Uuid> {
    sqlx::query_scalar!(
        "INSERT INTO work_item_checklists (board_id, work_item_id, title, created_by, position)
         VALUES ($1, $2, $3, $4, (SELECT COALESCE(max(position), 0) + 1 FROM work_item_checklists WHERE work_item_id = $2))
         RETURNING id",
        board,
        item,
        title,
        by,
    )
    .fetch_one(&mut **tx)
    .await
}

/// Adds a sub-item to the end of checklist `checklist` on the item, or of
/// its last one if that's `None`. `title` is already trimmed and checked.
pub async fn add(
    db: &PgPool,
    board: Uuid,
    number: i32,
    checklist: Option<Uuid>,
    by: Uuid,
    title: &str,
) -> sqlx::Result<Outcome<SubItem>> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    if count(&mut tx, item).await? >= SubItem::MAX_PER_ITEM {
        return Ok(Outcome::Full);
    }
    let checklist = match checklist {
        Some(id) if is_on(&mut tx, item, id).await? => id,
        Some(_) => return Ok(Outcome::Gone),
        None => last_or_new(&mut tx, board, item, Some(by)).await?,
    };
    let added = sqlx::query_as!(
        SubItem,
        "INSERT INTO work_item_subitems (work_item_id, checklist_id, title, created_by, position)
         VALUES ($1, $2, $3, $4, (SELECT COALESCE(max(position), 0) + 1 FROM work_item_subitems WHERE checklist_id = $2))
         RETURNING id, title, done",
        item,
        checklist,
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

/// Puts a sub-item into checklist `checklist` on the same item (its own if
/// that's `None`), just before sub-item `before` there, or last if that's
/// `None` (or isn't there). False if there's no such sub-item or checklist
/// on the item, or it's in the trash.
pub async fn place(
    db: &PgPool,
    board: Uuid,
    number: i32,
    id: Uuid,
    checklist: Option<Uuid>,
    before: Option<Uuid>,
) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(false);
    };
    let Some(own) = sqlx::query_scalar!(
        "SELECT checklist_id FROM work_item_subitems WHERE id = $1 AND work_item_id = $2",
        id,
        item,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    let to = checklist.unwrap_or(own);
    if to != own && !is_on(&mut tx, item, to).await? {
        return Ok(false);
    }
    let mut order = sqlx::query_scalar!(
        "SELECT id FROM work_item_subitems WHERE checklist_id = $1 AND id <> $2 ORDER BY position, created_at",
        to,
        id,
    )
    .fetch_all(&mut *tx)
    .await?;
    insert_before(&mut order, id, |other| Some(*other) == before);
    sqlx::query!("UPDATE work_item_subitems SET checklist_id = $2 WHERE id = $1 AND checklist_id <> $2", id, to)
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "UPDATE work_item_subitems t SET position = o.position::int
         FROM unnest($2::uuid[]) WITH ORDINALITY AS o (id, position)
         WHERE t.checklist_id = $1 AND t.id = o.id AND t.position <> o.position",
        to,
        &order,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Moves a sub-item from item `number` to the end of item `to`'s last
/// checklist (made if it has none), on the same board, ticked or not as it
/// was.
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
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM work_item_subitems WHERE id = $1 AND work_item_id = $2) AS "found!""#,
        id,
        from_item,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Ok(Outcome::Gone);
    }
    let checklist = last_or_new(&mut tx, board, to_item, None).await?;
    sqlx::query!(
        "UPDATE work_item_subitems
         SET work_item_id = $2, checklist_id = $3,
             position = (SELECT COALESCE(max(position), 0) + 1 FROM work_item_subitems WHERE checklist_id = $3)
         WHERE id = $4 AND work_item_id = $1",
        from_item,
        to_item,
        checklist,
        id,
    )
    .execute(&mut *tx)
    .await?;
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

// --- Checklists ---------------------------------------------------------------

/// Adds an empty checklist to the end of the item's. `title` is already
/// trimmed and checked.
pub async fn add_checklist(
    db: &PgPool,
    board: Uuid,
    number: i32,
    by: Uuid,
    title: &str,
) -> sqlx::Result<Outcome<Checklist>> {
    let mut tx = db.begin().await?;
    let Some(item) = lock_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    let had = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM work_item_checklists WHERE work_item_id = $1"#, item)
        .fetch_one(&mut *tx)
        .await?;
    if had as usize >= Checklist::MAX_PER_ITEM {
        return Ok(Outcome::Full);
    }
    let id = insert_checklist(&mut tx, board, item, Some(by), title).await?;
    tx.commit().await?;
    Ok(Outcome::Done(Checklist { id, title: title.to_owned(), items: Vec::new() }))
}

/// Renames one of the item's checklists; `title` is already trimmed and
/// checked. False if there's no such checklist on the item, or it's in
/// the trash.
pub async fn rename_checklist(db: &PgPool, board: Uuid, number: i32, id: Uuid, title: &str) -> sqlx::Result<bool> {
    sqlx::query!(
        "UPDATE work_item_checklists c SET title = $4
         FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE c.id = $3 AND c.work_item_id = w.id AND w.board_id = $1 AND w.number = $2
           AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
        id,
        title,
    )
    .one(db)
    .await
}

/// Deletes one of the item's checklists, and its sub-items with it. False
/// if there's no such checklist on the item, or it's in the trash.
pub async fn delete_checklist(db: &PgPool, board: Uuid, number: i32, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query!(
        "DELETE FROM work_item_checklists c USING work_items w, spaces s
         WHERE c.id = $3 AND c.work_item_id = w.id AND s.id = w.space_id
           AND w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
        id,
    )
    .one(db)
    .await
}
