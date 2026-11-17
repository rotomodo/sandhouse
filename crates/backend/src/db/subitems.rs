//! A work item's checklists and their sub-items
//! (`models::work_item::{Checklist, SubItem}`), in its document
//! (`WorkItemBody::checklists`, each kept by id). Found through their item,
//! by board and number, so one board's can't be reached through another's;
//! callers check the person may edit the item (and, moving one, the item
//! it goes to). Each change is an edit to the document by whoever made it,
//! merged with what others edit meanwhile.
//!
//! Like their item, they can't be changed while it (or its todo board) is
//! in the trash. An item's checklists are in the order they were added,
//! and each checklist's sub-items in the order they were put in: new ones
//! and ones moved in go last. A sub-item added or moved in without a
//! checklist named goes in the item's last one, made ("Checklist") if it
//! has none.

use sqlx::{PgPool, Postgres, Transaction, types::Uuid};

use super::{
    space_docs::{self, Changed},
    work_items::{self, Opened, open_live},
};
use models::{
    inbox::NoticeKind,
    order::insert_before,
    work_item::{
        Checklist, ChecklistBody, SubItem, SubItemBody, SubItemChange, WorkItemBody, WorkItemInput, WorkItemState,
    },
};

/// What a change to a sub-item or checklist came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Done(T),
    /// No such item (or sub-item, or checklist), or it's in the trash.
    Gone,
    /// The item it would go on has as many as it can have already
    /// (`SubItem::MAX_PER_ITEM`, `Checklist::MAX_PER_ITEM`).
    Full,
    /// Its document's rules refuse it, for this reason (it was over a
    /// limit already, from edits merged together).
    Refused(String),
}

/// What `space_docs` says of a change, as one of these: `Changed` is
/// `Outcome` but for `Full`.
impl<T> From<Changed<T>> for Outcome<T> {
    fn from(changed: Changed<T>) -> Self {
        match changed {
            Changed::Done(answer) => Outcome::Done(answer),
            Changed::Gone => Outcome::Gone,
            Changed::Refused(why) => Outcome::Refused(why),
        }
    }
}

/// The item's sub-items in order, every checklist's, in the trash or not.
pub async fn list(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<SubItem>> {
    Ok(checklists(db, board, number).await?.into_iter().flat_map(|list| list.items).collect())
}

/// The item's checklists in order, each with its sub-items, in the trash
/// or not.
pub async fn checklists(db: &PgPool, board: Uuid, number: i32) -> sqlx::Result<Vec<Checklist>> {
    let Some(id) = work_items::id_of(db, board, number).await? else {
        return Ok(Vec::new());
    };
    let body = space_docs::value_of_as::<WorkItemBody>(db, id).await?;
    Ok(body.map(|body| body.checklists()).unwrap_or_default())
}

/// Opens item `number` (`work_items::open_live`), changes its body with
/// `edit`, and saves it by `by`, all in one transaction. `edit` answers
/// with what came of it; only `Done` is saved.
async fn edit<T>(
    db: &PgPool,
    board: Uuid,
    number: i32,
    by: Uuid,
    edit: impl FnOnce(&mut WorkItemBody) -> Outcome<T>,
) -> sqlx::Result<Outcome<T>> {
    let mut tx = db.begin().await?;
    let Some(mut item) = open_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    let mut body: WorkItemBody = item.doc.value_as()?;
    let answer = match edit(&mut body) {
        Outcome::Done(answer) => answer,
        other => return Ok(other),
    };
    if let Some(failed) = put(&mut tx, &mut item, by, &body).await? {
        return Ok(failed);
    }
    tx.commit().await?;
    Ok(Outcome::Done(answer))
}

/// Saves `body` into `item`'s document (`space_docs::replace`), in `tx`:
/// `None` if it's saved, else what came of it instead.
async fn put<T>(
    tx: &mut Transaction<'_, Postgres>,
    item: &mut Opened,
    by: Uuid,
    body: &WorkItemBody,
) -> sqlx::Result<Option<Outcome<T>>> {
    Ok(space_docs::replace(tx, &mut item.doc, by, body).await?.failed::<T>().map(Outcome::from))
}

fn id_of(id: Uuid) -> String {
    id.to_string()
}

fn count(body: &WorkItemBody) -> usize {
    body.checklists.iter().map(|list| list.items.len()).sum()
}

/// Where sub-item `id` is: its checklist's index and its own there.
fn find(body: &WorkItemBody, id: Uuid) -> Option<(usize, usize)> {
    let id = id_of(id);
    body.checklists
        .iter()
        .enumerate()
        .find_map(|(at, list)| list.items.iter().position(|item| item.id == id).map(|of| (at, of)))
}

/// The index of checklist `id`, if it's the body's.
fn list_at(body: &WorkItemBody, id: Uuid) -> Option<usize> {
    let id = id_of(id);
    body.checklists.iter().position(|list| list.id == id)
}

/// The index of the body's last checklist, made (`Checklist::DEFAULT_TITLE`)
/// if it has none: where a sub-item goes when none is named.
fn last_or_new(body: &mut WorkItemBody) -> usize {
    if body.checklists.is_empty() {
        body.checklists.push(ChecklistBody {
            id: id_of(Uuid::new_v4()),
            title: Checklist::DEFAULT_TITLE.into(),
            items: Vec::new(),
        });
    }
    body.checklists.len() - 1
}

/// Takes sub-item `id` out of the body, if it's there.
fn take(body: &mut WorkItemBody, id: Uuid) -> Option<SubItemBody> {
    let (at, of) = find(body, id)?;
    Some(body.checklists[at].items.remove(of))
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
    edit(db, board, number, by, |body| {
        if count(body) >= SubItem::MAX_PER_ITEM {
            return Outcome::Full;
        }
        let at = match checklist {
            Some(id) => match list_at(body, id) {
                Some(at) => at,
                None => return Outcome::Gone,
            },
            None => last_or_new(body),
        };
        let added = SubItem { id: Uuid::new_v4(), title: title.to_owned(), done: false };
        body.checklists[at].items.push(SubItemBody { id: id_of(added.id), title: added.title.clone(), done: false });
        Outcome::Done(added)
    })
    .await
}

/// Adds sub-items titled `titles`, in order and unticked, to the end of the
/// item's checklist titled `checklist` (case doesn't matter; made, last,
/// if it has none by that title), or of its last one (made if it has none)
/// if that's `None`: all in one change. `titles` and `checklist` are
/// already trimmed and checked. `Full` if they don't all fit beside its
/// own; `Refused` if a new checklist doesn't.
pub async fn add_many(
    db: &PgPool,
    board: Uuid,
    number: i32,
    checklist: Option<&str>,
    by: Uuid,
    titles: &[String],
) -> sqlx::Result<Outcome<Vec<SubItem>>> {
    edit(db, board, number, by, |body| {
        if count(body) + titles.len() > SubItem::MAX_PER_ITEM {
            return Outcome::Full;
        }
        let at = match checklist {
            None => last_or_new(body),
            Some(title) => {
                let title_lower = title.to_lowercase();
                match body.checklists.iter().position(|list| list.title.to_lowercase() == title_lower) {
                    Some(at) => at,
                    None if body.checklists.len() >= Checklist::MAX_PER_ITEM => {
                        return Outcome::Refused(format!(
                            "this work item has {} checklists already, the most it can have",
                            Checklist::MAX_PER_ITEM
                        ));
                    }
                    None => {
                        let id = id_of(Uuid::new_v4());
                        body.checklists.push(ChecklistBody { id, title: title.to_owned(), items: Vec::new() });
                        body.checklists.len() - 1
                    }
                }
            }
        };
        let added: Vec<SubItem> =
            titles.iter().map(|title| SubItem { id: Uuid::new_v4(), title: title.clone(), done: false }).collect();
        let items = &mut body.checklists[at].items;
        items.extend(added.iter().map(|sub| SubItemBody { id: id_of(sub.id), title: sub.title.clone(), done: false }));
        Outcome::Done(added)
    })
    .await
}

/// Changes a sub-item's title or ticks it, by `by`; `change` is already
/// checked. `Gone` if there's no such sub-item on the item, or it's in
/// the trash.
pub async fn change(
    db: &PgPool,
    board: Uuid,
    number: i32,
    id: Uuid,
    change: &SubItemChange,
    by: Uuid,
) -> sqlx::Result<Outcome<()>> {
    edit(db, board, number, by, |body| {
        let Some((at, of)) = find(body, id) else {
            return Outcome::Gone;
        };
        let item = &mut body.checklists[at].items[of];
        match change {
            SubItemChange::Title(title) => item.title = title.clone(),
            SubItemChange::Done(done) => item.done = *done,
        }
        Outcome::Done(())
    })
    .await
}

/// Puts a sub-item into checklist `checklist` on the same item (its own if
/// that's `None`), just before sub-item `before` there, or last if that's
/// `None` (or isn't there). `Gone` if there's no such sub-item or
/// checklist on the item, or it's in the trash.
pub async fn place(
    db: &PgPool,
    board: Uuid,
    number: i32,
    id: Uuid,
    checklist: Option<Uuid>,
    before: Option<Uuid>,
    by: Uuid,
) -> sqlx::Result<Outcome<()>> {
    edit(db, board, number, by, |body| {
        let Some((own, _)) = find(body, id) else {
            return Outcome::Gone;
        };
        let to = match checklist {
            None => own,
            Some(list) => match list_at(body, list) {
                Some(to) => to,
                None => return Outcome::Gone,
            },
        };
        let Some(item) = take(body, id) else {
            return Outcome::Gone;
        };
        let before = before.map(id_of);
        insert_before(&mut body.checklists[to].items, item, |other| Some(&other.id) == before.as_ref());
        Outcome::Done(())
    })
    .await
}

/// Moves a sub-item from item `number` to the end of item `to`'s last
/// checklist (made if it has none), on the same board, ticked or not as it
/// was, by `by`: both documents in one transaction.
pub async fn move_to(db: &PgPool, board: Uuid, number: i32, id: Uuid, to: i32, by: Uuid) -> sqlx::Result<Outcome<()>> {
    if to == number {
        return Ok(Outcome::Done(()));
    }
    let mut tx = db.begin().await?;
    let Some((mut from, mut into)) = open_both(&mut tx, board, number, to).await? else {
        return Ok(Outcome::Gone);
    };
    let (mut from_body, mut into_body): (WorkItemBody, WorkItemBody) = (from.doc.value_as()?, into.doc.value_as()?);
    if count(&into_body) >= SubItem::MAX_PER_ITEM {
        return Ok(Outcome::Full);
    }
    let Some(item) = take(&mut from_body, id) else {
        return Ok(Outcome::Gone);
    };
    let at = last_or_new(&mut into_body);
    into_body.checklists[at].items.push(item);
    for (item, body) in [(&mut from, &from_body), (&mut into, &into_body)] {
        if let Some(failed) = put(&mut tx, item, by, body).await? {
            return Ok(failed);
        }
    }
    tx.commit().await?;
    Ok(Outcome::Done(()))
}

/// Opens items `a` and `b` (`open_live`), in that order, but locking the
/// lower number first, so two moves the other way round can't each wait
/// on the other. `None` if either can't be changed.
async fn open_both(
    tx: &mut Transaction<'_, Postgres>,
    board: Uuid,
    a: i32,
    b: i32,
) -> sqlx::Result<Option<(Opened, Opened)>> {
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    let Some(first) = open_live(tx, board, first).await? else {
        return Ok(None);
    };
    let Some(second) = open_live(tx, board, second).await? else {
        return Ok(None);
    };
    Ok(Some(if a < b { (first, second) } else { (second, first) }))
}

/// Makes a sub-item a work item of its own, by `by`: added to the same
/// todo board with its title, in Todo (or Done, if it was ticked), in the
/// same cycle as the item it was on, and gone from that item's checklist,
/// with the board's members told of it (`inbox::notify_members`), in one
/// transaction. Returns the new item's number.
pub async fn promote(db: &PgPool, board: Uuid, number: i32, id: Uuid, by: Uuid) -> sqlx::Result<Outcome<i32>> {
    let mut tx = db.begin().await?;
    let Some(mut item) = open_live(&mut tx, board, number).await? else {
        return Ok(Outcome::Gone);
    };
    let mut body: WorkItemBody = item.doc.value_as()?;
    let Some(sub) = take(&mut body, id) else {
        return Ok(Outcome::Gone);
    };
    let state = if sub.done { WorkItemState::Done } else { WorkItemState::Todo };
    let input = WorkItemInput::new(sub.title, state);
    // Made first: it takes the board's row, which goes before the item's
    // (written when its document is saved; see `db::work_items`).
    let Some(created) = work_items::create_in(&mut tx, board, item.space, by, &input, item.cycle).await? else {
        return Ok(Outcome::Gone);
    };
    if let Some(failed) = put(&mut tx, &mut item, by, &body).await? {
        return Ok(failed);
    }
    let made = work_items::id_of(&mut *tx, board, created).await?.ok_or(sqlx::Error::RowNotFound)?;
    super::inbox::notify_members(&mut *tx, board, NoticeKind::WorkItem, by, Some(made)).await?;
    tx.commit().await?;
    Ok(Outcome::Done(created))
}

/// Deletes a sub-item, by `by`. `Gone` if there's no such sub-item on the
/// item, or it's in the trash.
pub async fn delete(db: &PgPool, board: Uuid, number: i32, id: Uuid, by: Uuid) -> sqlx::Result<Outcome<()>> {
    edit(db, board, number, by, |body| match take(body, id) {
        Some(_) => Outcome::Done(()),
        None => Outcome::Gone,
    })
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
    edit(db, board, number, by, |body| {
        if body.checklists.len() >= Checklist::MAX_PER_ITEM {
            return Outcome::Full;
        }
        let added = Checklist { id: Uuid::new_v4(), title: title.to_owned(), items: Vec::new() };
        body.checklists.push(ChecklistBody { id: id_of(added.id), title: added.title.clone(), items: Vec::new() });
        Outcome::Done(added)
    })
    .await
}
