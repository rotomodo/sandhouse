//! A work item's checklists and their sub-items: adding them (into a
//! checklist by title), ticking and renaming them, reordering or moving
//! them to another work item, making one a work item of its own, and
//! deleting them. Each is the app's own action
//! (`actions::work_items`), so it takes what the app takes: Edit on the
//! item's todo board (and on the other item's, moving one there).
//! `get_work_item` lists them (`checklists_json`).

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Need, Tool, ToolResult, board_id, number_schema, object, refused, uuid, work_items::item_json};
use crate::{
    actions,
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    work_item::{Checklist, SubItem},
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "add_subitems",
        run: handler!(add_subitems),
        title: "Add sub-items to a work item",
        description: "Adds sub-items (checklist steps) to the end of one of a work item's checklists, in the order given, unticked: the one titled `checklist` (made if there's none by that title), or its last (made, \"Checklist\", if it has none). \
Use it to break a work item into steps. A work item holds at most 100.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "number": number_schema(),
                    "titles": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": SubItem::MAX_PER_ITEM,
                        "items": { "type": "string", "minLength": 1, "maxLength": SubItem::MAX_TITLE },
                        "description": "One title per sub-item.",
                    },
                    "checklist": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": Checklist::MAX_TITLE,
                        "description": "The title of the checklist to add them to (case doesn't matter); made if the item has none by that title. Left out: its last.",
                    },
                }),
                &["board_id", "number", "titles"],
            )
        },
    },
    Tool {
        name: "update_subitem",
        run: handler!(update_subitem),
        title: "Tick or rename a sub-item",
        description: "Marks a sub-item done or not done, renames it, or both. Its id is in get_work_item's `checklists`.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "number": number_schema(),
                    "subitem_id": subitem_id(),
                    "done": { "type": "boolean" },
                    "title": { "type": "string", "minLength": 1, "maxLength": SubItem::MAX_TITLE },
                }),
                &["board_id", "number", "subitem_id"],
            )
        },
    },
    Tool {
        name: "move_subitem",
        run: handler!(move_subitem),
        title: "Reorder a sub-item, or move it to another work item",
        description: "With `to`, moves a sub-item to the end of another work item's last checklist (any todo board on the same board), ticked or not as it was. \
Without `to`, reorders it within its own work item: just before sub-item `before` (which may be in another of its checklists), or last in its own checklist if that's left out.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "number": number_schema(),
                    "subitem_id": subitem_id(),
                    "to": { "type": "integer", "minimum": 1, "description": "The number of the work item to move it to." },
                    "before": uuid("The id of the sub-item, on the same work item, to put it just before (in that one's checklist). Only without `to`."),
                }),
                &["board_id", "number", "subitem_id"],
            )
        },
    },
    Tool {
        name: "promote_subitem",
        run: handler!(promote_subitem),
        title: "Make a sub-item a work item",
        description: "Makes a sub-item a work item of its own: added to the same todo board with its title (Todo, or Done if it was ticked), in the same cycle as the work item it was on, and taken off that one's checklist. Returns the new work item.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "number": number_schema(), "subitem_id": subitem_id() }),
                &["board_id", "number", "subitem_id"],
            )
        },
    },
    Tool {
        name: "delete_subitem",
        run: handler!(delete_subitem),
        title: "Delete a sub-item",
        description: "Deletes a sub-item from a work item. It doesn't go to the trash: it's gone.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({ "board_id": board_id(), "number": number_schema(), "subitem_id": subitem_id() }),
                &["board_id", "number", "subitem_id"],
            )
        },
    },
];

fn subitem_id() -> Value {
    uuid("The sub-item's id, from get_work_item's `checklists`.")
}

/// Sub-items as tools give them: id, title and whether they're done.
fn subitems_json(list: &[SubItem]) -> Value {
    list.iter().map(|subitem| json!({ "id": subitem.id, "title": subitem.title, "done": subitem.done })).collect()
}

/// Checklists as tools give them: id, title and their sub-items.
pub(super) fn checklists_json(lists: &[Checklist]) -> Value {
    lists
        .iter()
        .map(|list| json!({ "id": list.id, "title": list.title, "subitems": subitems_json(&list.items) }))
        .collect()
}

/// The work item's checklists as they are now.
async fn now(ctx: &Ctx<'_>, board: Uuid, number: i32) -> ToolResult {
    let lists = db::subitems::checklists(&ctx.state.db, board, number).await?;
    Ok(json!({ "number": number, "checklists": checklists_json(&lists) }))
}

#[derive(Deserialize)]
struct AddSubItems {
    board_id: Uuid,
    number: i32,
    titles: Vec<String>,
    checklist: Option<String>,
}

/// The titles trimmed, if they're all fine and fit beside the `existing`
/// ones; or why not, naming the one that isn't.
fn checked_titles(titles: &[String], existing: usize) -> Result<Vec<String>, String> {
    if titles.is_empty() {
        return Err("give at least one title".into());
    }
    if existing + titles.len() > SubItem::MAX_PER_ITEM {
        return Err(format!(
            "that would make {} sub-items, and a work item holds at most {}",
            existing + titles.len(),
            SubItem::MAX_PER_ITEM
        ));
    }
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let title = title.trim().to_owned();
            SubItem::validate_title(&title).map(|()| title).map_err(|err| format!("title {}: {err}", i + 1))
        })
        .collect()
}

async fn add_subitems(ctx: &Ctx<'_>, args: AddSubItems) -> ToolResult {
    ctx.within(args.board_id, Holder::WorkItem(args.number), Need::Write(Permission::Edit)).await?;
    // All checked before any goes in, so a bad one doesn't leave half.
    let existing = db::subitems::list(&ctx.state.db, args.board_id, args.number).await?.len();
    let titles = match checked_titles(&args.titles, existing) {
        Ok(titles) => titles,
        Err(why) => return refused(why),
    };
    let checklist = match args.checklist.as_deref().map(str::trim) {
        None => None,
        Some(name) => {
            let lists = db::subitems::checklists(&ctx.state.db, args.board_id, args.number).await?;
            match lists.iter().find(|list| list.title.to_lowercase() == name.to_lowercase()) {
                Some(list) => Some(list.id),
                None => Some(
                    actions::work_items::add_checklist(&ctx.actor, args.board_id, args.number, name.to_owned())
                        .await?
                        .id,
                ),
            }
        }
    };
    for title in titles {
        actions::work_items::add_subitem(&ctx.actor, args.board_id, args.number, checklist, title).await?;
    }
    now(ctx, args.board_id, args.number).await
}

#[derive(Deserialize)]
struct UpdateSubItem {
    board_id: Uuid,
    number: i32,
    subitem_id: Uuid,
    done: Option<bool>,
    title: Option<String>,
}

async fn update_subitem(ctx: &Ctx<'_>, args: UpdateSubItem) -> ToolResult {
    use models::work_item::SubItemChange;
    if args.done.is_none() && args.title.is_none() {
        return refused("give `done`, `title` or both");
    }
    let (board, number, id) = (args.board_id, args.number, args.subitem_id);
    if let Some(title) = args.title {
        actions::work_items::change_subitem(&ctx.actor, board, number, id, SubItemChange::Title(title)).await?;
    }
    if let Some(done) = args.done {
        actions::work_items::change_subitem(&ctx.actor, board, number, id, SubItemChange::Done(done)).await?;
    }
    now(ctx, board, number).await
}

#[derive(Deserialize)]
struct MoveSubItem {
    board_id: Uuid,
    number: i32,
    subitem_id: Uuid,
    to: Option<i32>,
    before: Option<Uuid>,
}

async fn move_subitem(ctx: &Ctx<'_>, args: MoveSubItem) -> ToolResult {
    let (board, number, id) = (args.board_id, args.number, args.subitem_id);
    match args.to.filter(|to| *to != number) {
        Some(_) if args.before.is_some() => {
            refused("`before` only reorders within its own work item; move it with `to`, then reorder it there")
        }
        Some(to) => {
            actions::work_items::move_subitem(&ctx.actor, board, number, id, to).await?;
            now(ctx, board, to).await
        }
        None => {
            actions::work_items::place_subitem(&ctx.actor, board, number, id, None, args.before).await?;
            now(ctx, board, number).await
        }
    }
}

#[derive(Deserialize)]
struct SubItemArgs {
    board_id: Uuid,
    number: i32,
    subitem_id: Uuid,
}

async fn promote_subitem(ctx: &Ctx<'_>, args: SubItemArgs) -> ToolResult {
    let item = actions::work_items::promote_subitem(&ctx.actor, args.board_id, args.number, args.subitem_id).await?;
    item_json(ctx, &item).await
}

async fn delete_subitem(ctx: &Ctx<'_>, args: SubItemArgs) -> ToolResult {
    actions::work_items::delete_subitem(&ctx.actor, args.board_id, args.number, args.subitem_id).await?;
    now(ctx, args.board_id, args.number).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_checked_all_at_once() {
        let titles = |list: &[&str]| list.iter().map(|title| title.to_string()).collect::<Vec<_>>();
        assert_eq!(checked_titles(&titles(&[" Sketch ", "Ink"]), 0).unwrap(), ["Sketch", "Ink"]);
        assert!(checked_titles(&[], 0).is_err());
        let err = checked_titles(&titles(&["Sketch", "  "]), 0).unwrap_err();
        assert!(err.starts_with("title 2:"), "{err}");
        assert!(checked_titles(&titles(&["One", "Two"]), SubItem::MAX_PER_ITEM - 1).is_err());
        assert!(checked_titles(&titles(&["One"]), SubItem::MAX_PER_ITEM - 1).is_ok());
    }
}
