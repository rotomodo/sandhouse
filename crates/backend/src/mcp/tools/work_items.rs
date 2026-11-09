//! Work items on todo boards: listing, reading, adding and changing them
//! (assignees by username, states and priorities by slug, labels by name),
//! moving them between columns, and the trash; the todo boards' labels;
//! and comments. Their checklists and sub-items are in `subitems.rs`.

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolError, ToolResult, board_id, enum_schema, members_named, number_schema, object, one_of, refused,
    space_id, spaces_of, subitems,
};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    space::SpaceKind,
    work_item::{
        Comment, Label, LabelColor, LabelInput, Priority, WorkItem, WorkItemChange, WorkItemInput, WorkItemState,
    },
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_work_items",
        run: handler!(list_work_items),
        title: "List work items",
        description: "Work items on a board's todo boards (or one of them): number, title, state, priority, assignee, due date, and how many sub-items are done. Done and cancelled ones only if asked.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("Only this todo board."),
                    "state": state_schema(),
                    "include_closed": { "type": "boolean", "default": false, "description": "Include done and cancelled items." },
                }),
                &["board_id"],
            )
        },
    },
    Tool {
        name: "get_work_item",
        run: handler!(get_work_item),
        title: "Get a work item",
        description: "A work item in full, with its Markdown description, its labels, its checklists (each with its sub-items and their ids) and its comments, by its number (#12 is 12).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "create_work_item",
        run: handler!(create_work_item),
        title: "Add a work item",
        description: "Adds a work item to a todo board (the board's first, unless space_id says). Assign it by username; the assignee must be on the board. Labels are by name, from list_labels.",
        writes: true,
        destructive: false,
        schema: || object(work_item_fields(true), &["board_id", "title"]),
    },
    Tool {
        name: "update_work_item",
        run: handler!(update_work_item),
        title: "Change a work item",
        description: "Changes any of a work item's title, description, state, priority, assignee (a username, or \"\" for nobody), due date (YYYY-MM-DD, or \"\" for none) and labels (all of them, by name; [] for none).",
        writes: true,
        destructive: false,
        schema: || object(work_item_fields(false), &["board_id", "number"]),
    },
    Tool {
        name: "trash_work_item",
        run: handler!(trash_work_item),
        title: "Move a work item to the trash",
        description: "Moves a work item to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "move_work_item",
        run: handler!(move_work_item),
        title: "Move a work item",
        description: "Moves a work item on its todo board: into another state's column, and to a place in it, just before another work item (by number), or last there if `before` is left out. \
Leave out `state` to reorder it within its column. To only change its state (putting it on top of the new column), update_work_item does that too.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "number": number_schema(),
                    "state": state_schema(),
                    "before": { "type": "integer", "minimum": 1, "description": "The number of the work item to put it just before, in the same column. Left out: last in the column." },
                }),
                &["board_id", "number"],
            )
        },
    },
    Tool {
        name: "restore_work_item",
        run: handler!(restore_work_item),
        title: "Restore a work item from the trash",
        description: "Takes a work item out of the board's trash, back onto its todo board, on top of its state's column.",
        writes: true,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "list_labels",
        run: handler!(list_labels),
        title: "List labels",
        description: "The labels on a board's todo boards (or one of them), by name, with their colors. Each todo board has its own; a work item carries any of its own todo board's.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("Only this todo board.") }), &["board_id"])
        },
    },
    Tool {
        name: "create_label",
        run: handler!(create_label),
        title: "Add a label",
        description: "Adds a label to a todo board (the board's first, unless space_id says). Names are unique on a todo board, whatever their case. Put it on work items with update_work_item's `labels`.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The todo board to add it to; the board's first if left out."),
                    "name": { "type": "string", "minLength": 1, "maxLength": LabelInput::MAX_NAME },
                    "color": enum_schema::<LabelColor>(),
                }),
                &["board_id", "name"],
            )
        },
    },
    Tool {
        name: "add_work_item_comment",
        run: handler!(add_work_item_comment),
        title: "Comment on a work item",
        description: "Adds a comment (Markdown) to a work item, as you. Whoever it @mentions by username, and whoever the item is assigned to, hear of it in their inbox.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "number": number_schema(),
                    "body": { "type": "string", "minLength": 1, "maxLength": Comment::MAX_BODY, "description": "Markdown." },
                }),
                &["board_id", "number", "body"],
            )
        },
    },
];

fn state_schema() -> Value {
    enum_schema::<WorkItemState>()
}

fn work_item_fields(new: bool) -> Value {
    let mut fields = json!({
        "board_id": board_id(),
        "title": { "type": "string", "maxLength": WorkItemInput::MAX_TITLE },
        "description": { "type": "string", "maxLength": WorkItemInput::MAX_DESCRIPTION, "description": "Markdown." },
        "state": state_schema(),
        "priority": enum_schema::<Priority>(),
        "assignee": { "type": "string", "description": "A board member's username; \"\" for nobody." },
        "due_on": { "type": "string", "description": "YYYY-MM-DD; \"\" for no due date." },
        "labels": {
            "type": "array",
            "maxItems": LabelInput::MAX_PER_ITEM,
            "items": { "type": "string" },
            "description": "Every label it should carry, by name (its todo board's, from list_labels); [] for none.",
        },
    });
    if new {
        fields["space_id"] = space_id("The todo board to add it to; the board's first if left out.");
    } else {
        fields["number"] = number_schema();
    }
    fields
}

#[derive(Deserialize)]
struct ListWorkItems {
    board_id: Uuid,
    space_id: Option<Uuid>,
    state: Option<String>,
    #[serde(default)]
    include_closed: bool,
}

async fn list_work_items(ctx: &Ctx<'_>, args: ListWorkItems) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let state = match args.state.as_deref() {
        None => None,
        Some(slug) => {
            Some(WorkItemState::from_slug(slug).ok_or_else(|| ToolError::Refused(one_of::<WorkItemState>("state")))?)
        }
    };
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Todo).await?;
    let mut items = Vec::new();
    for space in spaces {
        for item in db::work_items::list(db, args.board_id, space).await? {
            let wanted = match state {
                Some(state) => item.state == state,
                None => args.include_closed || !item.state.is_closed(),
            };
            if wanted {
                items.push(json!({
                    "number": item.number,
                    "title": item.title,
                    "state": item.state.slug(),
                    "priority": item.priority.slug(),
                    "assignee": item.assignee.as_ref().and_then(|user| user.username.clone()),
                    "due_on": item.due_on,
                    "space_id": item.space_id,
                    "subitems": { "done": item.subitems.done, "total": item.subitems.total },
                    "labels": label_names(db, &item).await?,
                    "comments": item.comments,
                }));
            }
        }
    }
    Ok(json!({ "work_items": items }))
}

#[derive(Deserialize)]
struct ItemArgs {
    board_id: Uuid,
    number: i32,
}

async fn get_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::WorkItem(args.number), Need::Read).await?;
    let item = find_item(ctx, args.board_id, args.number).await?;
    let mut found = item_json(ctx, &item).await?;
    let db = &ctx.state.db;
    let checklists = db::subitems::checklists(db, args.board_id, args.number).await?;
    found["checklists"] = subitems::checklists_json(&checklists);
    let comments = db::item_comments::list(db, args.board_id, args.number).await?;
    found["comments"] = comments.iter().map(comment_json).collect();
    Ok(found)
}

/// A comment as tools give it.
fn comment_json(comment: &Comment) -> Value {
    json!({
        "id": comment.id,
        "author": comment.author.as_ref().and_then(|user| user.username.clone()),
        "body": comment.body,
        "created_at": comment.created_at,
        "edited_at": comment.edited_at,
    })
}

/// The names of an item's labels, in name order.
async fn label_names(db: &sqlx::PgPool, item: &WorkItem) -> Result<Vec<String>, ToolError> {
    if item.labels.is_empty() {
        return Ok(Vec::new());
    }
    let labels = db::labels::list(db, item.board_id, item.space_id).await?;
    Ok(labels.into_iter().filter(|label| item.labels.contains(&label.id)).map(|label| label.name).collect())
}

/// The work item numbered `number` on `board`.
async fn find_item(ctx: &Ctx<'_>, board: Uuid, number: i32) -> Result<WorkItem, ToolError> {
    match db::work_items::find(&ctx.state.db, board, number).await? {
        Some(item) => Ok(item),
        None => refused(format!("no work item #{number} on this board")),
    }
}

/// A work item as tools give it (without its checklists or comments).
pub(super) async fn item_json(ctx: &Ctx<'_>, item: &WorkItem) -> ToolResult {
    Ok(json!({
        // For links to it from pages ([](item:work-item/<id>)); tools take
        // its number.
        "id": item.id,
        "number": item.number,
        "title": item.title,
        "description": item.description,
        "state": item.state.slug(),
        "priority": item.priority.slug(),
        "assignee": item.assignee.as_ref().and_then(|user| user.username.clone()),
        "due_on": item.due_on,
        "space_id": item.space_id,
        "created_by": item.created_by.as_ref().and_then(|user| user.username.clone()),
        "updated_at": item.updated_at,
        "in_trash": item.trashed_at.is_some(),
        "labels": label_names(&ctx.state.db, item).await?,
        "subitems": { "done": item.subitems.done, "total": item.subitems.total },
        "comments": item.comments,
        "url": ctx.url(format!("/boards/{}/items/{}", item.board_id, item.number)),
    }))
}

#[derive(Deserialize)]
struct WorkItemFields {
    board_id: Uuid,
    /// Only for changing one.
    number: Option<i32>,
    /// Only for adding one.
    space_id: Option<Uuid>,
    title: Option<String>,
    description: Option<String>,
    state: Option<String>,
    priority: Option<String>,
    /// A username; "" for nobody.
    assignee: Option<String>,
    /// YYYY-MM-DD; "" for none.
    due_on: Option<String>,
    /// Label names; all the item should carry.
    labels: Option<Vec<String>>,
}

/// The ids of todo board `space`'s labels named `names` (case doesn't
/// matter); refused, naming it, if one isn't there.
async fn labels_named(ctx: &Ctx<'_>, board: Uuid, space: Uuid, names: &[String]) -> Result<Vec<Uuid>, ToolError> {
    let labels = db::labels::list(&ctx.state.db, board, space).await?;
    names
        .iter()
        .map(|name| {
            let name = name.trim();
            labels
                .iter()
                .find(|label| label.name.to_lowercase() == name.to_lowercase())
                .map(|label| label.id)
                .ok_or_else(|| {
                    ToolError::Refused(format!(
                        "this todo board has no label called “{name}”; add it with create_label"
                    ))
                })
        })
        .collect()
}

/// Gives item `number` (on todo board `space`) the labels named, if any
/// were given, and returns it as it is now.
async fn set_labels(
    ctx: &Ctx<'_>,
    board: Uuid,
    space: Uuid,
    item: WorkItem,
    names: &Option<Vec<String>>,
) -> Result<WorkItem, ToolError> {
    let Some(names) = names else {
        return Ok(item);
    };
    let labels = labels_named(ctx, board, space, names).await?;
    Ok(actions::work_items::change(&ctx.actor, board, item.number, WorkItemChange::Labels(labels)).await?)
}

/// `fields` applied to `input` (which the action then trims and checks).
async fn apply(
    ctx: &Ctx<'_>,
    board: Uuid,
    fields: &WorkItemFields,
    mut input: WorkItemInput,
) -> Result<WorkItemInput, ToolError> {
    if let Some(title) = &fields.title {
        input.title = title.clone();
    }
    if let Some(description) = &fields.description {
        input.description = description.clone();
    }
    if let Some(state) = &fields.state {
        input.state =
            WorkItemState::from_slug(state).ok_or_else(|| ToolError::Refused(one_of::<WorkItemState>("state")))?;
    }
    if let Some(priority) = &fields.priority {
        input.priority =
            Priority::from_slug(priority).ok_or_else(|| ToolError::Refused(one_of::<Priority>("priority")))?;
    }
    if let Some(assignee) = &fields.assignee {
        input.assignee_id = match assignee.trim().trim_start_matches('@') {
            "" => None,
            name => Some(members_named(ctx, board, &[name]).await?[0]),
        };
    }
    if let Some(due) = &fields.due_on {
        input.due_on = match due.trim() {
            "" => None,
            date => Some(
                NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .map_err(|_| ToolError::Refused("due_on is a date like 2026-11-30".into()))?,
            ),
        };
    }
    Ok(input)
}

async fn create_work_item(ctx: &Ctx<'_>, args: WorkItemFields) -> ToolResult {
    // One lookup of the caller's access for both checks (the actor keeps
    // it): to see the board's todo boards, then to add to the one it goes on.
    ctx.actor.reach(args.board_id).await?;
    let Some(&space) = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Todo).await?.first() else {
        return refused("the board has no todo board yet; add one with create_space (kind \"todo\")");
    };
    ctx.within(args.board_id, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    if args.title.as_deref().is_none_or(|title| title.trim().is_empty()) {
        return refused("give the work item a title");
    }
    let input = apply(ctx, args.board_id, &args, WorkItemInput::new(String::new(), WorkItemState::Todo)).await?;
    // Checked before it's added, so a wrong name doesn't leave an item
    // without its labels.
    if let Some(names) = &args.labels {
        labels_named(ctx, args.board_id, space, names).await?;
    }
    let item = actions::work_items::create(&ctx.actor, args.board_id, space, input).await?;
    let item = set_labels(ctx, args.board_id, space, item, &args.labels).await?;
    item_json(ctx, &item).await
}

/// A partial change, by usernames and slugs, made whole and saved by the
/// app's action.
async fn update_work_item(ctx: &Ctx<'_>, args: WorkItemFields) -> ToolResult {
    let Some(number) = args.number else {
        return refused("which work item? Give its number");
    };
    ctx.within(args.board_id, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let item = find_item(ctx, args.board_id, number).await?;
    if item.trashed_at.is_some() {
        return refused("that work item is in the trash; a member can restore it first");
    }
    let state_before = item.state;
    let input = apply(ctx, args.board_id, &args, WorkItemInput::from_item(&item)).await?;
    if let Some(names) = &args.labels {
        labels_named(ctx, args.board_id, item.space_id, names).await?;
    }
    let item = actions::work_items::update(&ctx.actor, args.board_id, number, input).await?;
    let item = set_labels(ctx, args.board_id, item.space_id, item, &args.labels).await?;
    // A new state puts it on top of its new column, as dragging it there
    // would. (`update` has already; this only renumbers the column, which
    // changes nothing the item says.)
    if item.state != state_before {
        db::work_items::set_state(&ctx.state.db, args.board_id, number, item.state).await?;
    }
    item_json(ctx, &item).await
}

async fn trash_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    actions::work_items::trash(&ctx.actor, args.board_id, args.number).await?;
    Ok(json!({ "trashed": args.number }))
}

#[derive(Deserialize)]
struct MoveWorkItem {
    board_id: Uuid,
    number: i32,
    state: Option<String>,
    before: Option<i32>,
}

async fn move_work_item(ctx: &Ctx<'_>, args: MoveWorkItem) -> ToolResult {
    let to = match args.state.as_deref().map(WorkItemState::from_slug) {
        Some(None) => return refused(one_of::<WorkItemState>("state")),
        Some(Some(state)) => state,
        // Checked before reading the item, so a board you can't reach
        // says so rather than "no such work item".
        None => {
            ctx.within(args.board_id, Holder::WorkItem(args.number), Need::Read).await?;
            find_item(ctx, args.board_id, args.number).await?.state
        }
    };
    if args.before == Some(args.number) {
        return refused("`before` is the work item itself; give another one, or leave it out to put it last");
    }
    actions::work_items::place(&ctx.actor, args.board_id, args.number, to, args.before).await?;
    item_json(ctx, &find_item(ctx, args.board_id, args.number).await?).await
}

async fn restore_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    actions::work_items::restore(&ctx.actor, args.board_id, args.number).await?;
    item_json(ctx, &find_item(ctx, args.board_id, args.number).await?).await
}

/// A label as tools give it.
fn label_json(label: &Label) -> Value {
    json!({ "id": label.id, "name": label.name, "color": label.color.slug(), "space_id": label.space_id })
}

#[derive(Deserialize)]
struct ListLabels {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_labels(ctx: &Ctx<'_>, args: ListLabels) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let mut labels = Vec::new();
    for space in spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Todo).await? {
        labels.extend(db::labels::list(&ctx.state.db, args.board_id, space).await?.iter().map(label_json));
    }
    Ok(json!({ "labels": labels }))
}

#[derive(Deserialize)]
struct CreateLabel {
    board_id: Uuid,
    space_id: Option<Uuid>,
    name: String,
    color: Option<String>,
}

async fn create_label(ctx: &Ctx<'_>, args: CreateLabel) -> ToolResult {
    ctx.actor.reach(args.board_id).await?;
    let Some(&space) = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Todo).await?.first() else {
        return refused("the board has no todo board yet; add one with create_space (kind \"todo\")");
    };
    ctx.within(args.board_id, Holder::Space(space), Need::Write(Permission::Edit)).await?;
    let color = match args.color.as_deref() {
        Some(slug) => LabelColor::from_slug(slug).ok_or_else(|| ToolError::Refused(one_of::<LabelColor>("color")))?,
        // The next color round, as the app picks one.
        None => LabelColor::next_after(db::labels::list(&ctx.state.db, args.board_id, space).await?.len()),
    };
    let labels =
        actions::work_items::create_label(&ctx.actor, args.board_id, space, LabelInput { name: args.name, color })
            .await?;
    Ok(json!({ "labels": labels.iter().map(label_json).collect::<Vec<_>>() }))
}

#[derive(Deserialize)]
struct AddComment {
    board_id: Uuid,
    number: i32,
    body: String,
}

async fn add_work_item_comment(ctx: &Ctx<'_>, args: AddComment) -> ToolResult {
    let comment = actions::work_items::add_comment(&ctx.actor, args.board_id, args.number, args.body).await?;
    Ok(comment_json(&comment))
}
