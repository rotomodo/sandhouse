//! A board's work items, on its todo boards (`api::work_items`, MCP's
//! `create_work_item`, `update_work_item` and `trash_work_item`).

use uuid::Uuid;

use super::{ActionError, Actor, ActionResult, Found, Need, invalid};
use crate::{
    models::{
        board::Permission,
        inbox::NoticeKind,
        work_item::{WorkItem, WorkItemInput},
    },
    server::db::{self, spaces::Holder},
};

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

/// Moves an item to the trash.
pub async fn trash(actor: &Actor<'_>, board: Uuid, number: i32) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Delete)).await?;
    db::work_items::trash(&actor.state.db, board, number, actor.user).await?.found(actor.say(
        "no such work item, or it's in the trash already",
        format!("no work item #{number}, or it's in the trash already"),
    ))
}

/// Trims and validates an input from someone who may edit `thing` (a todo
/// board, or an item on one), and checks its assignee is on the board too.
async fn checked(actor: &Actor<'_>, board: Uuid, thing: Holder, input: WorkItemInput) -> ActionResult<WorkItemInput> {
    actor.within(board, thing, Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    if let Some(assignee) = input.assignee_id {
        let theirs = db::boards::membership(&actor.state.db, board, assignee).await?;
        if !theirs.is_some_and(|m| m.is_member()) {
            return Err(ActionError::BadRequest("they aren't on this board".into()));
        }
    }
    Ok(input)
}
