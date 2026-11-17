//! A board's work items, on its todo boards (`api::work_items`, MCP's
//! `create_work_item`, `update_work_item`, `move_work_item`,
//! `trash_work_item` and `restore_work_item`); their checklists and
//! sub-items, comments, and the todo boards' cycles and labels. All need
//! the same as changing an item, `Permission::Edit` on its todo board,
//! but for changing a comment, which is its author's, and deleting one,
//! which editors (`Permission::Delete`) may do too.

use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::db::{self, cycles::Added, labels::Saved, space_docs::Changed, spaces::Holder, subitems::Outcome};
use models::{
    board::Permission,
    inbox::NoticeKind,
    work_item::{
        Checklist, Comment, Cycle, CycleInput, ItemPage, Label, LabelInput, SubItem, SubItemChange, TodoPage, WorkItem,
        WorkItemChange, WorkItemInput, WorkItemState,
    },
};

/// Item `number`'s page (`ItemPage`), for whoever may see the item. After
/// the access checks, two rounds of queries at once each (the item and its
/// comments, then its todo board's cycles and labels), not one request
/// and its checks per part.
pub async fn page(actor: &Actor<'_>, board: Uuid, number: i32) -> ActionResult<ItemPage> {
    actor.within(board, Holder::WorkItem(number), Need::Read).await?;
    let db = &actor.state.db;
    let (item, comments) =
        tokio::try_join!(db::work_items::find(db, board, number), db::item_comments::list(db, board, number))?;
    let item = item.found("no such work item".into())?;
    let (cycles, labels) =
        tokio::try_join!(db::cycles::list(db, board, item.space_id), db::labels::list(db, board, item.space_id))?;
    Ok(ItemPage { item, comments, cycles, labels })
}

/// Todo board `space`'s page (`TodoPage`), for whoever may see the space:
/// its items, cycles and labels and their layout, read at once after one
/// access check.
pub async fn todo_page(actor: &Actor<'_>, board: Uuid, space: Uuid) -> ActionResult<TodoPage> {
    actor.within(board, Holder::Space(space), Need::Read).await?;
    let db = &actor.state.db;
    let (items, cycles, labels, layout) = tokio::try_join!(
        db::work_items::list(db, board, space),
        db::cycles::list(db, board, space),
        db::labels::list(db, board, space),
        db::account::work_items_layout(db, actor.user)
    )?;
    Ok(TodoPage { items, cycles, labels, layout })
}

/// Adds an item to todo board `space` with the board's next number, on top
/// of its state's, tells the board's members, and returns it.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, input: WorkItemInput) -> ActionResult<WorkItem> {
    create_labelled(actor, board, space, input, Vec::new()).await
}

/// `create`, carrying `labels` (some of the todo board's) from the start:
/// the item, its labels and the members' notices in one transaction.
pub async fn create_labelled(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    input: WorkItemInput,
    labels: Vec<Uuid>,
) -> ActionResult<WorkItem> {
    actor.require_verified()?;
    let input = checked(actor, board, Holder::Space(space), input).await?;
    let labels = checked_labels(actor, board, Some(space), labels).await?;
    let db = &actor.state.db;
    let vanished = || actor.say("no such work item", "the work item vanished as it was made");
    let mut tx = db.begin().await?;
    let number = db::work_items::create_in(&mut tx, board, space, actor.user, &input, None)
        .await?
        .found(actor.say("no such todo board, or it's in the trash", "that todo board is gone or in the trash"))?;
    let id = db::work_items::id_of(&mut *tx, board, number).await?.found(vanished())?;
    if !labels.is_empty() {
        db::labels::set(&mut tx, board, id, space, &labels).await?;
    }
    db::inbox::notify_members(&mut *tx, board, NoticeKind::WorkItem, actor.user, Some(id)).await?;
    tx.commit().await?;
    db::work_items::find(db, board, number).await?.found(vanished())
}

/// Saves the whole item as changed, and returns it as saved. A new state
/// puts it on top of its new column (`db::work_items::update`).
pub async fn update(actor: &Actor<'_>, board: Uuid, number: i32, input: WorkItemInput) -> ActionResult<WorkItem> {
    update_labelled(actor, board, number, input, None).await
}

/// `update`, and if `labels` is `Some`, giving it exactly those (some of
/// its todo board's), in the same transaction.
pub async fn update_labelled(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    input: WorkItemInput,
    labels: Option<Vec<Uuid>>,
) -> ActionResult<WorkItem> {
    let input = checked(actor, board, Holder::WorkItem(number), input).await?;
    let db = &actor.state.db;
    let labels = match labels {
        Some(labels) if labels.is_empty() => Some(labels),
        Some(labels) => {
            let space = db::work_items::find(db, board, number).await?.map(|item| item.space_id);
            Some(checked_labels(actor, board, space, labels).await?)
        }
        None => None,
    };
    let gone = actor.say("no such work item, or it's in the trash", "that work item is gone or in the trash");
    let updated = db::work_items::update_labelled(db, board, number, &input, labels.as_deref(), actor.user).await?;
    changed(updated, gone)?;
    db::work_items::find(db, board, number)
        .await?
        .found(actor.say("no such work item", format!("no work item #{number} on this board")))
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
pub async fn place(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    to: WorkItemState,
    before: Option<i32>,
) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    db::work_items::place(&actor.state.db, board, number, to, before).await?.found(
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")),
    )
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
/// is now. Its description is its body document's (`actions::sync`).
pub async fn change(actor: &Actor<'_>, board: Uuid, number: i32, change: WorkItemChange) -> ActionResult<WorkItem> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let change = change.trimmed();
    change.validate().map_err(invalid)?;
    if let WorkItemChange::Assignee(Some(assignee)) = change {
        on_board(actor, board, assignee).await?;
    }
    if let WorkItemChange::Labels(labels) = &change
        && !labels.is_empty()
    {
        let item = db::work_items::find(&actor.state.db, board, number).await?.map(|item| item.space_id);
        on_todo_board(actor, board, item, labels).await?;
    }
    if let WorkItemChange::Cycle(Some(cycle)) = change {
        let theirs = db::cycles::space_of(&actor.state.db, board, cycle).await?;
        let item = db::work_items::find(&actor.state.db, board, number).await?.map(|item| item.space_id);
        if theirs.is_none() || theirs != item {
            return Err(ActionError::BadRequest("that cycle isn't on this item's todo board".into()));
        }
    }
    let db = &actor.state.db;
    let gone = || {
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash"))
    };
    changed(db::work_items::change(db, board, number, &change, actor.user).await?, gone())?;
    db::work_items::find(db, board, number).await?.found(gone())
}

/// What a change to an item came to, as an answer: `gone` if there was no
/// such item to change.
fn changed(changed: Changed<()>, gone: std::borrow::Cow<'static, str>) -> ActionResult<()> {
    match changed {
        Changed::Done(()) => Ok(()),
        Changed::Gone => Err(ActionError::NotFound(gone)),
        Changed::Refused(why) => Err(invalid(why)),
    }
}

/// That `user` is on the board, to be an item's assignee.
async fn on_board(actor: &Actor<'_>, board: Uuid, user: Uuid) -> ActionResult<()> {
    let theirs = db::boards::membership(&actor.state.db, board, user).await?;
    if !theirs.is_some_and(|m| m.is_member()) {
        return Err(ActionError::BadRequest("they aren't on this board".into()));
    }
    Ok(())
}

/// That `labels` are all todo board `space`'s (`None`: the item isn't
/// there, so none can be).
async fn on_todo_board(actor: &Actor<'_>, board: Uuid, space: Option<Uuid>, labels: &[Uuid]) -> ActionResult<()> {
    let theirs = match space {
        Some(space) => db::labels::list(&actor.state.db, board, space).await?,
        None => Vec::new(),
    };
    if labels.iter().any(|label| !theirs.iter().any(|their| their.id == *label)) {
        return Err(ActionError::BadRequest("that label isn't on this item's todo board".into()));
    }
    Ok(())
}

/// An item's `labels` sorted, without repeats, and checked: few enough,
/// and all todo board `space`'s.
async fn checked_labels(
    actor: &Actor<'_>,
    board: Uuid,
    space: Option<Uuid>,
    labels: Vec<Uuid>,
) -> ActionResult<Vec<Uuid>> {
    let labels = Label::trimmed_ids(labels);
    Label::validate_ids(&labels).map_err(invalid)?;
    if !labels.is_empty() {
        on_todo_board(actor, board, space, &labels).await?;
    }
    Ok(labels)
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

// --- Sub-items ----------------------------------------------------------------

fn subitem_gone(actor: &Actor<'_>, number: i32) -> ActionError {
    ActionError::NotFound(actor.say(
        "no such sub-item, or its work item is in the trash",
        format!("no such sub-item on #{number}, or it's in the trash"),
    ))
}

fn full(what: &str) -> ActionError {
    ActionError::BadRequest(format!("{what} has {} sub-items already, the most it can have", SubItem::MAX_PER_ITEM))
}

/// What a change to a sub-item or checklist came to, as an answer: `gone`
/// if there was no such thing, `full` if there's no room.
fn outcome<T>(outcome: Outcome<T>, gone: ActionError, full: impl FnOnce() -> ActionError) -> ActionResult<T> {
    match outcome {
        Outcome::Done(done) => Ok(done),
        Outcome::Gone => Err(gone),
        Outcome::Full => Err(full()),
        Outcome::Refused(why) => Err(invalid(why)),
    }
}

/// Adds a sub-item to the end of checklist `checklist` on item `number`,
/// or of its last checklist (made if it has none) if that's `None`.
pub async fn add_subitem(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    checklist: Option<Uuid>,
    title: String,
) -> ActionResult<SubItem> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let title = title.trim().to_owned();
    SubItem::validate_title(&title).map_err(invalid)?;
    let gone = ActionError::NotFound(actor.say(
        "no such work item or checklist, or it's in the trash",
        format!("no such checklist on work item #{number}, or it's in the trash"),
    ));
    let added = db::subitems::add(&actor.state.db, board, number, checklist, actor.user, &title).await?;
    outcome(added, gone, || full("this work item"))
}

/// Adds sub-items titled `titles`, in order, to the end of item `number`'s
/// checklist titled `checklist` (made if it has none by that title; case
/// doesn't matter), or of its last (made if it has none) if that's
/// `None`: all of them in one change, or none.
pub async fn add_subitems(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    checklist: Option<String>,
    titles: Vec<String>,
) -> ActionResult<Vec<SubItem>> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let titles = SubItem::checked_titles(&titles).map_err(invalid)?;
    let checklist = checklist.as_deref().map(checklist_title).transpose()?;
    let gone = ActionError::NotFound(
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")),
    );
    let added =
        db::subitems::add_many(&actor.state.db, board, number, checklist.as_deref(), actor.user, &titles).await?;
    outcome(added, gone, || {
        ActionError::BadRequest(format!(
            "that would make more than {} sub-items on this work item, the most it can have",
            SubItem::MAX_PER_ITEM
        ))
    })
}

/// Renames a sub-item or ticks it.
pub async fn change_subitem(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    id: Uuid,
    change: SubItemChange,
) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let change = change.trimmed();
    change.validate().map_err(invalid)?;
    let changed = db::subitems::change(&actor.state.db, board, number, id, &change, actor.user).await?;
    outcome(changed, subitem_gone(actor, number), || full("this work item"))
}

/// Puts a sub-item into checklist `checklist` on its item (its own if
/// that's `None`), just before `before` there, or last.
pub async fn place_subitem(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    id: Uuid,
    checklist: Option<Uuid>,
    before: Option<Uuid>,
) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let placed = db::subitems::place(&actor.state.db, board, number, id, checklist, before, actor.user).await?;
    outcome(placed, subitem_gone(actor, number), || full("this work item"))
}

/// Moves a sub-item to the end of another work item's checklist, on the
/// same board. They must be able to edit both.
pub async fn move_subitem(actor: &Actor<'_>, board: Uuid, number: i32, id: Uuid, to: i32) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    actor.within(board, Holder::WorkItem(to), Need::Write(Permission::Edit)).await?;
    let gone = ActionError::NotFound(actor.say(
        "no such sub-item, or one of the work items is in the trash",
        format!("no such sub-item on #{number}, or #{number} or #{to} is in the trash"),
    ));
    let moved = db::subitems::move_to(&actor.state.db, board, number, id, to, actor.user).await?;
    outcome(moved, gone, || full(&format!("#{to}")))
}

/// Makes a sub-item a work item of its own on the same todo board, telling
/// the board's members as adding one does, and returns it.
pub async fn promote_subitem(actor: &Actor<'_>, board: Uuid, number: i32, id: Uuid) -> ActionResult<WorkItem> {
    actor.require_verified()?;
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let db = &actor.state.db;
    let promoted = db::subitems::promote(db, board, number, id, actor.user).await?;
    let created = outcome(promoted, subitem_gone(actor, number), || subitem_gone(actor, number))?;
    db::work_items::find(db, board, created)
        .await?
        .found(actor.say("no such work item", "the work item vanished as it was made"))
}

/// Deletes a sub-item.
pub async fn delete_subitem(actor: &Actor<'_>, board: Uuid, number: i32, id: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let deleted = db::subitems::delete(&actor.state.db, board, number, id, actor.user).await?;
    outcome(deleted, subitem_gone(actor, number), || subitem_gone(actor, number))
}

// --- Checklists ---------------------------------------------------------------

/// Trims and checks a checklist's title.
fn checklist_title(title: &str) -> ActionResult<String> {
    let title = title.trim().to_owned();
    Checklist::validate_title(&title).map_err(invalid)?;
    Ok(title)
}

/// Adds an empty checklist to the end of item `number`'s.
pub async fn add_checklist(actor: &Actor<'_>, board: Uuid, number: i32, title: String) -> ActionResult<Checklist> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let title = checklist_title(&title)?;
    let gone = ActionError::NotFound(
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")),
    );
    let added = db::subitems::add_checklist(&actor.state.db, board, number, actor.user, &title).await?;
    outcome(added, gone, || {
        ActionError::BadRequest(format!(
            "this work item has {} checklists already, the most it can have",
            Checklist::MAX_PER_ITEM
        ))
    })
}

// --- Comments -----------------------------------------------------------------

fn comment_gone(actor: &Actor<'_>, number: i32) -> ActionError {
    ActionError::NotFound(actor.say(
        "no such comment, or its work item is in the trash",
        format!("no such comment on #{number}, or it's in the trash"),
    ))
}

/// Trims and checks a comment's text.
fn comment_body(body: &str) -> ActionResult<String> {
    let body = body.trim().to_owned();
    Comment::validate_body(&body).map_err(invalid)?;
    Ok(body)
}

/// Adds a comment to item `number`, telling whoever it @mentions and
/// whoever's on the item, and returns it.
pub async fn add_comment(actor: &Actor<'_>, board: Uuid, number: i32, body: String) -> ActionResult<Comment> {
    actor.require_verified()?;
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let body = comment_body(&body)?;
    db::item_comments::add(&actor.state.db, board, number, actor.user, &body).await?.found(
        actor.say("no such work item, or it's in the trash", format!("no work item #{number}, or it's in the trash")),
    )
}

/// Changes the text of one of their own comments on item `number`, and
/// returns it.
pub async fn edit_comment(
    actor: &Actor<'_>,
    board: Uuid,
    number: i32,
    id: Uuid,
    body: String,
) -> ActionResult<Comment> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let body = comment_body(&body)?;
    let Some(author) = db::item_comments::author_of(&actor.state.db, board, number, id).await? else {
        return Err(comment_gone(actor, number));
    };
    if author != Some(actor.user) {
        return Err(ActionError::Forbidden("only its author can change a comment".into()));
    }
    db::item_comments::edit(&actor.state.db, board, number, id, actor.user, &body)
        .await?
        .ok_or_else(|| comment_gone(actor, number))
}

/// Deletes a comment on item `number`: their own, or anyone's if they may
/// delete content.
pub async fn delete_comment(actor: &Actor<'_>, board: Uuid, number: i32, id: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let Some(author) = db::item_comments::author_of(&actor.state.db, board, number, id).await? else {
        return Err(comment_gone(actor, number));
    };
    if author != Some(actor.user) {
        actor.within(board, Holder::WorkItem(number), Need::Write(Permission::Delete)).await?;
    }
    if db::item_comments::delete(&actor.state.db, board, number, id).await? {
        Ok(())
    } else {
        Err(comment_gone(actor, number))
    }
}

// --- Labels -------------------------------------------------------------------

fn label_gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(actor.say(
        "no such label, or its todo board is in the trash",
        "that label is gone, or its todo board is in the trash",
    ))
}

/// What saving a label came to, as an answer: the todo board's labels as
/// they are now.
async fn label_saved(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    saved: Saved,
    name: &str,
) -> ActionResult<Vec<Label>> {
    match saved {
        Saved::Saved(_) => Ok(db::labels::list(&actor.state.db, board, space).await?),
        Saved::Gone => Err(label_gone(actor)),
        Saved::Taken => Err(ActionError::BadRequest(format!("there's a label called “{name}” already"))),
        Saved::Full => Err(ActionError::BadRequest(format!(
            "this todo board has {} labels already, the most it can have",
            LabelInput::MAX_PER_SPACE
        ))),
    }
}

/// The todo board label `id` is on, if they may change it.
async fn label_space(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<Uuid> {
    let Some(space) = db::labels::space_of(&actor.state.db, board, id).await? else {
        return Err(label_gone(actor));
    };
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    Ok(space)
}

/// Adds a label to todo board `space`, and returns its labels as they are
/// now.
pub async fn create_label(actor: &Actor<'_>, board: Uuid, space: Uuid, input: LabelInput) -> ActionResult<Vec<Label>> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    let saved = db::labels::create(&actor.state.db, board, space, actor.user, &input).await?;
    let saved = match saved {
        Saved::Gone => {
            return Err(ActionError::NotFound(
                actor.say("no such todo board, or it's in the trash", "that todo board is gone or in the trash"),
            ));
        }
        other => other,
    };
    label_saved(actor, board, space, saved, &input.name).await
}

/// Renames a label or changes its color, and returns its todo board's
/// labels as they are now.
pub async fn update_label(actor: &Actor<'_>, board: Uuid, id: Uuid, input: LabelInput) -> ActionResult<Vec<Label>> {
    let space = label_space(actor, board, id).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    let saved = db::labels::update(&actor.state.db, board, id, &input).await?;
    label_saved(actor, board, space, saved, &input.name).await
}

/// Deletes a label, taking it off every item, and returns its todo board's
/// labels as they are now.
pub async fn delete_label(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<Vec<Label>> {
    let space = label_space(actor, board, id).await?;
    if !db::labels::delete(&actor.state.db, board, id).await? {
        return Err(label_gone(actor));
    }
    Ok(db::labels::list(&actor.state.db, board, space).await?)
}

// --- Cycles -------------------------------------------------------------------

fn cycle_gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(actor.say(
        "no such cycle, or its todo board is in the trash",
        "that cycle is gone, or its todo board is in the trash",
    ))
}

/// The todo board cycle `id` is on, if they may change it.
async fn cycle_space(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<Uuid> {
    let Some(space) = db::cycles::space_of(&actor.state.db, board, id).await? else {
        return Err(cycle_gone(actor));
    };
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    Ok(space)
}

/// Adds a cycle to todo board `space`, and returns the board's cycles as
/// they are now.
pub async fn create_cycle(actor: &Actor<'_>, board: Uuid, space: Uuid, input: CycleInput) -> ActionResult<Vec<Cycle>> {
    actor.within(board, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    let db = &actor.state.db;
    match db::cycles::create(db, board, space, actor.user, &input).await? {
        Added::Added(_) => Ok(db::cycles::list(db, board, space).await?),
        Added::NoSpace => Err(ActionError::NotFound(
            actor.say("no such todo board, or it's in the trash", "that todo board is gone or in the trash"),
        )),
        Added::Full => Err(ActionError::BadRequest(format!(
            "this todo board has {} cycles already, the most it can have; delete an old one first",
            CycleInput::MAX_PER_SPACE
        ))),
    }
}

/// Renames a cycle or changes its dates, and returns its todo board's
/// cycles as they are now.
pub async fn update_cycle(actor: &Actor<'_>, board: Uuid, id: Uuid, input: CycleInput) -> ActionResult<Vec<Cycle>> {
    let space = cycle_space(actor, board, id).await?;
    let input = input.trimmed();
    input.validate().map_err(invalid)?;
    let db = &actor.state.db;
    if !db::cycles::update(db, board, id, &input).await? {
        return Err(cycle_gone(actor));
    }
    Ok(db::cycles::list(db, board, space).await?)
}

/// Deletes a cycle, leaving its items out of any, and returns its todo
/// board's cycles as they are now.
pub async fn delete_cycle(actor: &Actor<'_>, board: Uuid, id: Uuid) -> ActionResult<Vec<Cycle>> {
    let space = cycle_space(actor, board, id).await?;
    let db = &actor.state.db;
    if !db::cycles::delete(db, board, id).await? {
        return Err(cycle_gone(actor));
    }
    Ok(db::cycles::list(db, board, space).await?)
}
