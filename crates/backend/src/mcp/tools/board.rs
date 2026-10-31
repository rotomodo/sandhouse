//! Work items (moving, restoring), spaces (renaming, moving, who sees them,
//! trash) and custom apps' data.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, ItemArgs, Need, Tool, ToolResult, board_id, item_json, live_space, number_schema, object, one_of, refused,
    space_id, state_schema,
};
use crate::{
    actions,
    db::{self, spaces::Holder},
};
use models::{
    app::MAX_KEY,
    space::{Space, SpaceKind, Visibility},
    work_item::{WorkItem, WorkItemState},
};

pub(super) const TOOLS: &[Tool] = &[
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
        name: "update_space",
        run: handler!(update_space),
        title: "Rename a space",
        description: "Changes a space's title, its emoji (\"\" for the kind's own icon), or both. What's left out stays as it is.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space."),
                    "title": { "type": "string", "minLength": 1, "maxLength": Space::MAX_TITLE },
                    "emoji": { "type": "string", "description": "One emoji, or \"\" for the kind's icon." },
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "set_space_visibility",
        run: handler!(set_space_visibility),
        title: "Change who sees a space",
        description: "Changes who sees a space: `private` (only whoever added it; only they can make it so), `members` (only the board members named in `members`, by username, and you), `board` (everyone on the board) or `public` (anyone with the link: wiki, diagram, slides and study spaces only). \
Choosing members takes the Manage spaces permission unless you added the space; the whole board takes Manage spaces; public, and leaving public, take Publish spaces. \
Links to what's in it from texts that can then no longer see it say \"no longer visible\" to their readers.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space's id."),
                    "visibility": { "type": "string", "enum": ["private", "members", "board", "public"] },
                    "members": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "For `members`: the usernames of the board members who may see it (you're always among them).",
                    },
                }),
                &["board_id", "space_id", "visibility"],
            )
        },
    },
    Tool {
        name: "move_space",
        run: handler!(move_space),
        title: "Reorder a space",
        description: "Moves a space in the board's list of spaces: just before another space, or last if `before` is left out.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space to move."),
                    "before": space_id("The space to put it just before; left out, it goes last."),
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "trash_space",
        run: handler!(trash_space),
        title: "Move a space to the trash",
        description: "Moves a space, with everything in it (pages, work items, decks, diagrams, presentations, its app), to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("The space.") }), &["board_id", "space_id"])
        },
    },
    Tool {
        name: "restore_space",
        run: handler!(restore_space),
        title: "Restore a space from the trash",
        description: "Takes a space, with what went into the trash with it, out of the board's trash.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("The space, in the trash.") }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "set_app_data",
        run: handler!(set_app_data),
        title: "Write a custom app's data",
        description: "Keeps a JSON value under a key in what an app space's app keeps (what the app reads with sandhouse.get), in place of what was there. The app sees it the next time it reads.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The app space."),
                    "key": { "type": "string", "minLength": 1, "maxLength": MAX_KEY, "description": "The key, as the app uses it." },
                    "value": { "description": "Any JSON value." },
                }),
                &["board_id", "space_id", "key", "value"],
            )
        },
    },
    Tool {
        name: "delete_app_data",
        run: handler!(delete_app_data),
        title: "Delete a custom app's data",
        description: "Forgets what an app space's app keeps under a key, if anything.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The app space."),
                    "key": { "type": "string", "minLength": 1, "maxLength": MAX_KEY },
                }),
                &["board_id", "space_id", "key"],
            )
        },
    },
];

// --- Work items -------------------------------------------------------------

#[derive(Deserialize)]
struct MoveWorkItem {
    board_id: Uuid,
    number: i32,
    state: Option<String>,
    before: Option<i32>,
}

async fn find_item(ctx: &Ctx<'_>, board: Uuid, number: i32) -> Result<WorkItem, super::ToolError> {
    match db::work_items::find(&ctx.state.db, board, number).await? {
        Some(item) => Ok(item),
        None => refused(format!("no work item #{number} on this board")),
    }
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
    Ok(item_json(ctx, &find_item(ctx, args.board_id, args.number).await?))
}

async fn restore_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    actions::work_items::restore(&ctx.actor, args.board_id, args.number).await?;
    Ok(item_json(ctx, &find_item(ctx, args.board_id, args.number).await?))
}

// --- Spaces -----------------------------------------------------------------

fn space_json(ctx: &Ctx<'_>, space: &Space) -> Value {
    json!({
        "id": space.id,
        "kind": space.kind.slug(),
        "title": space.title,
        "emoji": space.emoji,
        "private": space.private,
        "visibility": space.visibility().slug(),
        "url": ctx.url(format!("/boards/{}/s/{}", space.board_id, space.id)),
    })
}

#[derive(Deserialize)]
struct UpdateSpace {
    board_id: Uuid,
    space_id: Uuid,
    title: Option<String>,
    emoji: Option<String>,
}

async fn update_space(ctx: &Ctx<'_>, args: UpdateSpace) -> ToolResult {
    if args.title.is_none() && args.emoji.is_none() {
        return refused("give a new title, an emoji, or both");
    }
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    let title = args.title.unwrap_or_else(|| space.title.clone());
    // Left out keeps the emoji; "" goes back to the kind's icon.
    let emoji = args.emoji.or_else(|| space.emoji.clone());
    actions::spaces::update(&ctx.actor, args.board_id, args.space_id, &title, emoji).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
}

#[derive(Deserialize)]
struct SetSpaceVisibility {
    board_id: Uuid,
    space_id: Uuid,
    visibility: String,
    #[serde(default)]
    members: Vec<String>,
}

async fn set_space_visibility(ctx: &Ctx<'_>, args: SetSpaceVisibility) -> ToolResult {
    let to = match args.visibility.as_str() {
        "private" => Visibility::Private,
        "board" => Visibility::Board,
        "public" => Visibility::Public,
        "members" => {
            if args.members.len() > Visibility::MAX_MEMBERS {
                return refused(format!("at most {} members", Visibility::MAX_MEMBERS));
            }
            let on_board = db::boards::settings(&ctx.state.db, args.board_id)
                .await?
                .map(|settings| settings.members)
                .unwrap_or_default();
            let mut members = Vec::new();
            for name in &args.members {
                let name = name.trim().trim_start_matches('@');
                match on_board.iter().find(|member| member.user.username.as_deref().is_some_and(|it| it.eq_ignore_ascii_case(name))) {
                    Some(member) => members.push(member.user.id),
                    None => return refused(format!("{name} isn't a member of this board")),
                }
            }
            Visibility::Members(members)
        }
        _ => return refused("`visibility` is one of private, members, board or public"),
    };
    actions::spaces::set_visibility(&ctx.actor, args.board_id, args.space_id, to).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
}

#[derive(Deserialize)]
struct MoveSpace {
    board_id: Uuid,
    space_id: Uuid,
    before: Option<Uuid>,
}

async fn move_space(ctx: &Ctx<'_>, args: MoveSpace) -> ToolResult {
    if args.before == Some(args.space_id) {
        return refused("`before` is the space itself; give another space, or leave it out to put it last");
    }
    actions::spaces::place(&ctx.actor, args.board_id, args.space_id, args.before).await?;
    let spaces = db::spaces::list(&ctx.state.db, args.board_id, ctx.user()).await?;
    Ok(json!({
        "moved": args.space_id,
        "spaces": spaces.iter().map(|space| json!({ "id": space.id, "title": space.title })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct SpaceArgs {
    board_id: Uuid,
    space_id: Uuid,
}

async fn trash_space(ctx: &Ctx<'_>, args: SpaceArgs) -> ToolResult {
    actions::spaces::trash(&ctx.actor, args.board_id, args.space_id).await?;
    Ok(json!({ "trashed": args.space_id }))
}

async fn restore_space(ctx: &Ctx<'_>, args: SpaceArgs) -> ToolResult {
    actions::spaces::restore(&ctx.actor, args.board_id, args.space_id).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
}

// --- Custom apps' data --------------------------------------------------------

#[derive(Deserialize)]
struct SetAppData {
    board_id: Uuid,
    space_id: Uuid,
    key: String,
    value: Value,
}

async fn set_app_data(ctx: &Ctx<'_>, args: SetAppData) -> ToolResult {
    // A clearer refusal than the action's for the wrong kind of space.
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::App]).await?;
    actions::apps::set_data(&ctx.actor, args.board_id, args.space_id, &args.key, &args.value.to_string()).await?;
    Ok(json!({ "key": args.key, "value": args.value }))
}

#[derive(Deserialize)]
struct DeleteAppData {
    board_id: Uuid,
    space_id: Uuid,
    key: String,
}

async fn delete_app_data(ctx: &Ctx<'_>, args: DeleteAppData) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::App]).await?;
    actions::apps::delete_data(&ctx.actor, args.board_id, args.space_id, &args.key).await?;
    Ok(json!({ "deleted": args.key }))
}
