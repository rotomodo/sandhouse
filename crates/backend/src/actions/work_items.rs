//! A board's work items, on its todo boards (`api::work_items`, MCP's
//! `create_work_item`, `update_work_item`, `move_work_item`,
//! `trash_work_item` and `restore_work_item`).

use uuid::Uuid;

use super::{ActionError, Actor, ActionResult, Found, Need, invalid};
use models::{
    board::Permission,
    inbox::NoticeKind,
    work_item::{WorkItem, WorkItemChange, WorkItemInput, WorkItemState},
};
use crate::db::{self, spaces::Holder};

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's, tells the board's members, and returns it.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, input: WorkItemInput) -> ActionResult<WorkItem> {
    actor.require_verified()?;
    let input = checked(actor, board, Holder::Space(space), input).await?;
    let db = &actor.state.db;
    let number = db::work_items::create(db, board, space, actor.user, &input)
        .await?
        .found(actor.say("no such todo board, or it's in the trash", "that todo board is gone or in the trash"))?;
    let item = db::work_items::find(db, board, number).await?.found(actor.say("no such work item", "the work item vanished as it was made"))?;
    db::inbox::notify_members(db, board, NoticeKind::WorkItem, actor.user, Some(item.id)).await?;
    Ok(item)
}

/// Saves the whole item as changed, and returns it as saved. A new state
/// puts it on top of its new column (`db::work_items::update`).
pub async fn update(actor: &Actor<'_>, board: Uuid, number: i32, input: WorkItemInput) -> ActionResult<WorkItem> {
    let input = checked(actor, board, Holder::WorkItem(number), input).await?;
    let db = &actor.state.db;
    db::work_items::update(db, board, number, &input)
        .await?
        .found(actor.say("no such work item, or it's in the trash", "that work item is gone or in the trash"))?;
    db::work_items::find(db, board, number).await?.found(actor.say("no such work item", format!("no work item #{number} on this board")))
}

/// Moves an item to the top of state `to`'s column, without touching the
/// rest of it.
pub async fn set_state(actor: &Actor<'_>, board: Uuid, number: i32, to: WorkItemState) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    db::work_items::set_state(&actor.state.db, board, number, to).await?.found(
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")),
    )
}

/// Puts an item where it was dragged: into state `to`'s column, just
/// before item `before`, or last there if that's `None`.
pub async fn place(actor: &Actor<'_>, board: Uuid, number: i32, to: WorkItemState, before: Option<i32>) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    db::work_items::place(&actor.state.db, board, number, to, before)
        .await?
        .found(actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")))
}

/// Moves an item to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, number: i32) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Delete)).await?;
    db::work_items::trash(&actor.state.db, board, number, actor.user).await?.found(actor.say(
        "no such work item, or it's in the trash already",
        format!("no work item #{number}, or it's in the trash already"),
    ))
}

/// Takes an item out of the trash, on top of its state's column.
pub async fn restore(actor: &Actor<'_>, board: Uuid, number: i32) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Delete)).await?;
    db::work_items::restore(&actor.state.db, board, number)
        .await?
        .found(actor.say("no such work item in the trash", format!("no work item #{number} in the trash")))
}

/// Changes one field of an item (`WorkItemChange`), and returns it as it
/// is now. Its description is edited together instead (`db::docs`).
pub async fn change(actor: &Actor<'_>, board: Uuid, number: i32, change: WorkItemChange) -> ActionResult<WorkItem> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let change = change.trimmed();
    change.validate().map_err(invalid)?;
    if let WorkItemChange::Assignee(Some(assignee)) = change {
        on_board(actor, board, assignee).await?;
    }
    let db = &actor.state.db;
    let gone = || actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash"));
    db::work_items::change(db, board, number, &change).await?.found(gone())?;
    db::work_items::find(db, board, number).await?.found(gone())
}

/// That `user` is on the board, to be an item's assignee.
async fn on_board(actor: &Actor<'_>, board: Uuid, user: Uuid) -> ActionResult<()> {
    let theirs = db::boards::membership(&actor.state.db, board, user).await?;
    if !theirs.is_some_and(|m| m.is_member()) {
        return Err(ActionError::BadRequest("they aren't on this board".into()));
    }
    Ok(())
}

/// Trims and validates an input from someone who may edit `thing` (a todo
/// board, or an item on one), and checks its assignee is on the board too.
async fn checked(actor: &Actor<'_>, board: Uuid, thing: Holder, input: WorkItemInput) -> ActionResult<WorkItemInput> {
    actor.within(board, thing, Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    if let Some(assignee) = input.assignee_id {
        on_board(actor, board, assignee).await?;
    }
    Ok(input)
}
