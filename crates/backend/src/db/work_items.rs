//! A board's work items, each on one of its todo boards (spaces). Callers
//! check the person is on the board and may do what they ask (see
//! `api::boards::ensure_can`), and that an assignee is on it too; items are
//! found by board and number, so one board's can't be reached through
//! another's. Numbers are per board, across its todo boards.
//!
//! An item is a row and a document (`models::work_item::WORK_ITEM`, with
//! the item's id): the row holds what's queried and notified on (number,
//! state, priority, assignee, due date, labels, cycle, place, trash), the
//! document what people write (title, description, checklists). The row
//! keeps a copy of the title and description, which saving the document
//! writes (`space_docs::save`). Both are made, trashed, put back and
//! deleted together, in one transaction. A change to both locks the
//! document first and the row after, as saving the document does, so two
//! changes can't each wait on the other; one that also takes the board's
//! row (a new number) takes it before writing the item's row, as moving
//! an item does.
//!
//! Each state's items on a todo board keep the order they were dragged into
//! (`position`, only compared within one state there). An item that lands
//! in a state any other way (added, its state changed, put back from the
//! trash) goes on top. An item in the trash is left out of the list and
//! can't be changed; it can still be opened, put back or deleted for good.
//! So is one whose todo board is in the trash, until it comes back.

use serde_json::Value;
use sqlx::{PgExecutor, PgPool, Postgres, Transaction, types::Uuid};

use super::{
    Affects,
    boards::lock_board,
    space_docs::{self, Changed, Open, Place},
};
use models::{
    order::insert_before,
    space_doc::{self, Kind},
    user::PublicUser,
    work_item::{
        Priority, SubItemCount, TrashedWorkItem, WORK_ITEM, WorkItem, WorkItemBody, WorkItemChange, WorkItemInput,
        WorkItemState,
    },
};

/// Builds a `WorkItem` from a row of the item's columns plus its assignee's
/// and creator's (`a_*`, `c_*`, all nullable) and its sub-items' counts
/// (`sub_*`). Each `query!` has its own row type, hence a macro.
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
            assignee: PublicUser::maybe(row.a_id, row.a_username, row.a_avatar_url),
            due_on: row.due_on,
            created_by: PublicUser::maybe(row.c_id, row.c_username, row.c_avatar_url),
            created_at: row.created_at,
            updated_at: row.updated_at,
            trashed_at: row.trashed_at,
            subitems: SubItemCount { done: row.sub_done, total: row.sub_total },
            cycle_id: row.cycle_id,
            labels: row.labels,
            comments: row.comments,
        }
    }};
}

/// What's on the todo board and not in the trash, each state's in its
/// order (the order across states means nothing).
pub async fn list(db: &PgPool, board: Uuid, space: Uuid) -> sqlx::Result<Vec<WorkItem>> {
    let rows = sqlx::query!(
        r#"SELECT w.id, w.board_id, w.space_id, w.number, w.title, w.description,
                  w.state AS "state: WorkItemState", w.priority AS "priority: Priority",
                  w.due_on, w.created_at, w.updated_at, w.trashed_at, w.cycle_id,
                  COALESCE((d.summary->>'done')::int, 0) AS "sub_done!",
                  COALESCE((d.summary->>'total')::int, 0) AS "sub_total!",
                  ARRAY(SELECT l.label_id FROM work_item_label_links l WHERE l.work_item_id = w.id) AS "labels!",
                  (SELECT count(*) FROM work_item_comments k WHERE k.work_item_id = w.id)::int AS "comments!",
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN space_docs d ON d.id = w.id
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
                  w.due_on, w.created_at, w.updated_at, w.trashed_at, w.cycle_id,
                  COALESCE((d.summary->>'done')::int, 0) AS "sub_done!",
                  COALESCE((d.summary->>'total')::int, 0) AS "sub_total!",
                  ARRAY(SELECT l.label_id FROM work_item_label_links l WHERE l.work_item_id = w.id) AS "labels!",
                  (SELECT count(*) FROM work_item_comments k WHERE k.work_item_id = w.id)::int AS "comments!",
                  a.id AS "a_id?", a.username AS a_username, a.avatar_url AS a_avatar_url,
                  c.id AS "c_id?", c.username AS c_username, c.avatar_url AS c_avatar_url
           FROM work_items w
           LEFT JOIN space_docs d ON d.id = w.id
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

/// A stored or new document that doesn't fit its kind, which shouldn't
/// happen.
fn unfit(why: impl ToString) -> sqlx::Error {
    sqlx::Error::Protocol(format!("a work item's document: {}", why.to_string()))
}

/// Item `id`'s document as its kind has it.
pub(super) fn body(open: &Open) -> sqlx::Result<WorkItemBody> {
    serde_json::from_value(space_doc::read(&open.doc)).map_err(unfit)
}

/// Makes the item's document `open` hold `body`, by `by`, in `tx` (not
/// committed). `Err` with why, if its kind's rules refuse it: the caller
/// drops `tx`.
pub(super) async fn put(
    tx: &mut Transaction<'_, Postgres>,
    open: &mut Open,
    by: Uuid,
    body: &WorkItemBody,
) -> sqlx::Result<Result<(), String>> {
    let value = serde_json::to_value(body).map_err(unfit)?;
    let changed = space_docs::change_open(tx, open, by, |now| {
        *now = value;
        Ok(())
    })
    .await?;
    Ok(match changed {
        Changed::Done(()) => Ok(()),
        Changed::Refused(why) => Err(why),
        Changed::Gone => Err("it's gone".into()),
    })
}

/// A work item that can be changed, open: its document locked. Its row is
/// locked when the document's save writes it (`space_docs::save`); trashing
/// it locks the document first, so it can't go in the trash meanwhile.
pub(super) struct Opened {
    pub id: Uuid,
    pub space: Uuid,
    pub cycle: Option<Uuid>,
    pub doc: Open,
}

/// Opens item `number` in `tx` if it can be changed: it, and its todo
/// board, out of the trash. Its document's row is locked, not its own
/// (see the top of this file).
pub(super) async fn open_live(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    number: i32,
) -> sqlx::Result<Option<Opened>> {
    let Some(id) = sqlx::query_scalar!("SELECT id FROM work_items WHERE board_id = $1 AND number = $2", board, number)
        .fetch_optional(&mut **tx)
        .await?
    else {
        return Ok(None);
    };
    let Some(doc) = space_docs::open(tx, board, id).await? else {
        return Ok(None);
    };
    if !doc.live || doc.kind.name() != WORK_ITEM.name() {
        return Ok(None);
    }
    let row = sqlx::query!(
        "SELECT w.space_id, w.cycle_id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.id = $1 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|row| Opened { id, space: row.space_id, cycle: row.cycle_id, doc }))
}

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's, and returns the number. `None` if the space isn't one
/// of the board's todo boards, or is in the trash. `input` is already
/// validated.
pub async fn create(
    db: &PgPool,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    input: &WorkItemInput,
) -> sqlx::Result<Option<i32>> {
    let mut tx = db.begin().await?;
    let number = create_in(&mut tx, board, space, by, input, None).await?;
    tx.commit().await?;
    Ok(number)
}

/// `create`, inside a transaction, in cycle `cycle` (one of the space's,
/// or none): the row, and its document holding the title and description.
/// Every new work item is made here.
pub async fn create_in(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    space: Uuid,
    by: Uuid,
    input: &WorkItemInput,
    cycle: Option<Uuid>,
) -> sqlx::Result<Option<i32>> {
    let todo = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM spaces
                          WHERE id = $2 AND board_id = $1 AND kind = 'todo' AND trashed_at IS NULL) AS "todo!""#,
        board,
        space,
    )
    .fetch_one(&mut **tx)
    .await?;
    if !todo {
        return Ok(None);
    }
    let body =
        WorkItemBody { title: input.title.clone(), description: input.description.clone(), checklists: Vec::new() };
    let value = WORK_ITEM.parse(serde_json::to_value(&body).map_err(unfit)?).map_err(|err| unfit(err.0))?;
    // Locks the board's row until commit, so two at once get different
    // numbers.
    let number = sqlx::query_scalar!(
        "UPDATE boards SET work_item_seq = work_item_seq + 1 WHERE id = $1 RETURNING work_item_seq",
        board,
    )
    .fetch_one(&mut **tx)
    .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO work_items
             (board_id, space_id, number, title, description, state, priority, assignee_id, due_on, created_by, position, cycle_id)
         VALUES ($1, $10, $2, $3, $4, $5, $6, $7, $8, $9,
                 (SELECT COALESCE(min(position), 0) - 1 FROM work_items
                  WHERE space_id = $10 AND state = $5 AND trashed_at IS NULL),
                 (SELECT id FROM work_item_cycles WHERE id = $11 AND space_id = $10))
         RETURNING id",
        board,
        number,
        WORK_ITEM.title(&value),
        value["description"].as_str().unwrap_or_default(),
        input.state as WorkItemState,
        input.priority as Priority,
        input.assignee_id,
        input.due_on,
        by,
        space,
        cycle,
    )
    .fetch_one(&mut **tx)
    .await?;
    space_docs::create(tx, Place { board, space, parent: None }, id, &WORK_ITEM, &value, by).await?;
    Ok(Some(number))
}

/// Saves a change to the whole item, by `by`: its title and description
/// into its document (merged with what others have typed meanwhile), the
/// rest into its row; a new state puts it on top of that state's. `Gone`
/// if there's no such item, or it (or its todo board) is in the trash.
pub async fn update(
    db: &PgPool,
    board: Uuid,
    number: i32,
    input: &WorkItemInput,
    by: Uuid,
) -> sqlx::Result<Changed<()>> {
    update_labelled(db, board, number, input, None, by).await
}

/// `update`, and if `labels` is `Some`, giving the item exactly those
/// (`labels::set`: any that aren't its todo board's are left out), in the
/// same transaction.
pub async fn update_labelled(
    db: &PgPool,
    board: Uuid,
    number: i32,
    input: &WorkItemInput,
    labels: Option<&[Uuid]>,
    by: Uuid,
) -> sqlx::Result<Changed<()>> {
    let mut tx = db.begin().await?;
    let Some(mut item) = open_live(&mut tx, board, number).await? else {
        return Ok(Changed::Gone);
    };
    let mut body = body(&item.doc)?;
    body.title = input.title.clone();
    body.description = input.description.clone();
    if let Err(why) = put(&mut tx, &mut item.doc, by, &body).await? {
        return Ok(Changed::Refused(why));
    }
    // In SET, `state` is still the old one.
    sqlx::query!(
        "UPDATE work_items w
         SET state = $2, priority = $3, assignee_id = $4, due_on = $5,
             position = CASE WHEN w.state = $2 THEN w.position ELSE (
                 SELECT COALESCE(min(o.position), 0) - 1 FROM work_items o
                 WHERE o.space_id = w.space_id AND o.state = $2 AND o.trashed_at IS NULL
             ) END
         WHERE w.id = $1",
        item.id,
        input.state as WorkItemState,
        input.priority as Priority,
        input.assignee_id,
        input.due_on,
    )
    .execute(&mut *tx)
    .await?;
    if let Some(labels) = labels {
        super::labels::set(&mut tx, board, item.id, item.space, labels).await?;
    }
    tx.commit().await?;
    Ok(Changed::Done(()))
}

/// The item's id, in the trash or not.
pub async fn id_of(db: impl PgExecutor<'_>, board: Uuid, number: i32) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!("SELECT id FROM work_items WHERE board_id = $1 AND number = $2", board, number)
        .fetch_optional(db)
        .await
}

/// Changes one field of an item, by `by`, leaving the rest as they are;
/// `change` is already validated. Its title goes into its document; a new
/// state puts it on top of its column (`set_state`). `Gone` if there's no
/// such item, or it (or its todo board) is in the trash.
pub async fn change(
    db: &PgPool,
    board: Uuid,
    number: i32,
    change: &WorkItemChange,
    by: Uuid,
) -> sqlx::Result<Changed<()>> {
    let done = |changed: bool| if changed { Changed::Done(()) } else { Changed::Gone };
    // Each: only an item out of the trash, on a todo board that is too.
    match change {
        WorkItemChange::State(state) => set_state(db, board, number, *state).await.map(done),
        WorkItemChange::Title(title) => retitle(db, board, number, title, by).await,
        WorkItemChange::Priority(priority) => sqlx::query!(
            "UPDATE work_items w SET priority = $3
             WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL
               AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = w.space_id AND s.trashed_at IS NULL)",
            board,
            number,
            *priority as Priority,
        )
        .one(db)
        .await
        .map(done),
        WorkItemChange::Assignee(assignee) => sqlx::query!(
            "UPDATE work_items w SET assignee_id = $3
             WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL
               AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = w.space_id AND s.trashed_at IS NULL)",
            board,
            number,
            *assignee,
        )
        .one(db)
        .await
        .map(done),
        WorkItemChange::Due(due) => sqlx::query!(
            "UPDATE work_items w SET due_on = $3
             WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL
               AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = w.space_id AND s.trashed_at IS NULL)",
            board,
            number,
            *due,
        )
        .one(db)
        .await
        .map(done),
        // Only one of the item's own todo board's cycles.
        WorkItemChange::Cycle(cycle) => sqlx::query!(
            "UPDATE work_items w SET cycle_id = $3
             WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL
               AND EXISTS (SELECT 1 FROM spaces s WHERE s.id = w.space_id AND s.trashed_at IS NULL)
               AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM work_item_cycles c WHERE c.id = $3 AND c.space_id = w.space_id))",
            board,
            number,
            *cycle,
        )
        .one(db)
        .await
        .map(done),
        WorkItemChange::Labels(labels) => set_labels(db, board, number, labels).await.map(done),
    }
}

/// Gives an item a new title, in its document.
async fn retitle(db: &PgPool, board: Uuid, number: i32, title: &str, by: Uuid) -> sqlx::Result<Changed<()>> {
    let mut tx = db.begin().await?;
    let Some(mut item) = open_live(&mut tx, board, number).await? else {
        return Ok(Changed::Gone);
    };
    let changed = space_docs::change_open(&mut tx, &mut item.doc, by, |value| {
        value["title"] = Value::String(title.to_owned());
        Ok(())
    })
    .await?;
    if changed == Changed::Done(()) {
        tx.commit().await?;
    }
    Ok(changed)
}

/// Gives an item exactly `labels`, leaving out any that aren't its todo
/// board's. False if there's no such item, or it (or its todo board) is in
/// the trash.
async fn set_labels(db: &PgPool, board: Uuid, number: i32, labels: &[Uuid]) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT w.id, w.space_id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL
         FOR UPDATE OF w",
        board,
        number,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    super::labels::set(&mut tx, board, row.id, row.space_id, labels).await?;
    // A change to the item, as its other fields' are (its updated_at).
    sqlx::query!("UPDATE work_items SET updated_at = now() WHERE id = $1", row.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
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
pub async fn place(
    db: &PgPool,
    board: Uuid,
    number: i32,
    state: WorkItemState,
    before: Option<i32>,
) -> sqlx::Result<bool> {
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
pub(super) async fn live_space(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    number: i32,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar!(
        "SELECT w.space_id FROM work_items w JOIN spaces s ON s.id = w.space_id
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NULL AND s.trashed_at IS NULL",
        board,
        number,
    )
    .fetch_optional(&mut **tx)
    .await
}

/// The numbers of `state`'s items on todo board `space` in order, but for
/// `except`.
async fn group(
    tx: &mut Transaction<'_, Postgres>,
    space: Uuid,
    state: WorkItemState,
    except: i32,
) -> sqlx::Result<Vec<i32>> {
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

/// Moves an item to the trash, its document with it. False if there's no
/// such item, or it's there already.
pub async fn trash(db: &PgPool, board: Uuid, number: i32, by: Uuid) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    // The document first (see the top of this file).
    sqlx::query!(
        "UPDATE space_docs SET trashed_at = now(), trashed_by = $3
         WHERE id = (SELECT id FROM work_items WHERE board_id = $1 AND number = $2) AND trashed_at IS NULL",
        board,
        number,
        by,
    )
    .execute(&mut *tx)
    .await?;
    let trashed = sqlx::query!(
        "UPDATE work_items SET trashed_at = now(), trashed_by = $3
         WHERE board_id = $1 AND number = $2 AND trashed_at IS NULL",
        board,
        number,
        by,
    )
    .one(&mut *tx)
    .await?;
    if trashed {
        tx.commit().await?;
    }
    Ok(trashed)
}

/// Takes an item out of the trash, its document with it, on top of its
/// state's. False if there's no such item in the trash.
pub async fn restore(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    sqlx::query!(
        "UPDATE space_docs SET trashed_at = NULL, trashed_by = NULL
         WHERE id = (SELECT id FROM work_items WHERE board_id = $1 AND number = $2) AND trashed_at IS NOT NULL",
        board,
        number,
    )
    .execute(&mut *tx)
    .await?;
    let restored = sqlx::query!(
        "UPDATE work_items w
         SET trashed_at = NULL, trashed_by = NULL,
             position = (SELECT COALESCE(min(o.position), 0) - 1 FROM work_items o
                         WHERE o.space_id = w.space_id AND o.state = w.state AND o.trashed_at IS NULL)
         WHERE w.board_id = $1 AND w.number = $2 AND w.trashed_at IS NOT NULL",
        board,
        number,
    )
    .one(&mut *tx)
    .await?;
    if restored {
        tx.commit().await?;
    }
    Ok(restored)
}

/// Deletes an item for good, with its document. Only from the trash: false
/// if there's no such item there. Its number isn't handed out again.
pub async fn delete(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<bool> {
    let mut tx = db.begin().await?;
    sqlx::query!(
        "DELETE FROM space_docs
         WHERE id = (SELECT id FROM work_items WHERE board_id = $1 AND number = $2 AND trashed_at IS NOT NULL)",
        board,
        number,
    )
    .execute(&mut *tx)
    .await?;
    let deleted = sqlx::query!(
        "DELETE FROM work_items WHERE board_id = $1 AND number = $2 AND trashed_at IS NOT NULL",
        board,
        number,
    )
    .one(&mut *tx)
    .await?;
    if deleted {
        tx.commit().await?;
    }
    Ok(deleted)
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
             AND space_visible(s.id, s.private_to, s.members_only, $2)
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
            trashed_by: PublicUser::maybe(row.u_id, row.u_username, row.u_avatar_url),
        })
        .collect())
}

/// Work items on the board whose title or description contains `text`
/// (ignoring case), out of the trash and not on someone else's private
/// todo board, by number, newest first.
pub async fn search(
    db: &PgPool,
    board: Uuid,
    viewer: Uuid,
    text: &str,
    limit: i64,
) -> sqlx::Result<Vec<(i32, String, WorkItemState)>> {
    let pattern = format!("%{}%", super::pages::like_escape(text));
    let rows = sqlx::query!(
        r#"SELECT w.number, w.title, w.state AS "state: WorkItemState"
           FROM work_items w JOIN spaces s ON s.id = w.space_id
           WHERE w.board_id = $1 AND w.trashed_at IS NULL AND s.trashed_at IS NULL
             AND (w.title ILIKE $2 OR w.description ILIKE $2)
             AND space_visible(s.id, s.private_to, s.members_only, $4)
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
