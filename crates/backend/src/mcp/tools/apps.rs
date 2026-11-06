//! App spaces' custom apps: reading and writing an app's HTML, and the data
//! it keeps.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, live_space, object, space_id};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    app::{MAX_KEY, MAX_SOURCE},
    board::Permission,
    space::SpaceKind,
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "get_app",
        run: handler!(get_app),
        title: "Read a custom app",
        description: "The HTML of an app space's custom app (empty if nobody has written it yet), with how to write one.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("The app space.") }), &["board_id", "space_id"])
        },
    },
    Tool {
        name: "set_app",
        run: handler!(set_app),
        title: "Write a custom app",
        description: APP_GUIDE,
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The app space (make one with create_space, kind \"app\")."),
                    "source": { "type": "string", "maxLength": MAX_SOURCE, "description": "The whole HTML file, replacing what's there. Empty takes the space back to having no app." },
                }),
                &["board_id", "space_id", "source"],
            )
        },
    },
    Tool {
        name: "get_app_data",
        run: handler!(get_app_data),
        title: "Read a custom app's data",
        description: "What an app space's app keeps (through sandhouse.set): each key with its JSON value, by key, optionally only keys starting with a prefix.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The app space."),
                    "prefix": { "type": "string", "description": "Only keys starting with this." },
                }),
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

/// How to write an app, for `set_app`'s description and `get_app`'s answer.
const APP_GUIDE: &str = "Writes an app space's custom app: one self-contained HTML file (styles and scripts inline; scripts from CDNs and fetches to other sites work), replacing what's there. \
It runs in a sandboxed frame with no access to SandHouse but a global `sandhouse` object, every call returning a promise: \
get(key) -> value or null; set(key, value) keeps any JSON value under a key (up to 200 characters), shared by everyone on the board; delete(key); \
list(prefix) -> [{ key, value, updatedAt, updatedBy }] sorted by key; me() -> { id, username, canEdit }; board() -> { id, name }; \
onChange(callback) calls back with every entry when anyone changes something (checked every few seconds). \
set and delete reject for people whose role can't edit, so show the error. Limits: values 64 KB of JSON, 2000 keys and 4 MB per app, 512 KB of HTML. \
Make it look good in light and dark (prefers-color-scheme) and on phones. Keep one record per key (e.g. \"vote:<id>\") rather than one big value, so two people's changes don't overwrite each other.";

#[derive(Deserialize)]
struct AppArgs {
    board_id: Uuid,
    space_id: Uuid,
}

async fn get_app(ctx: &Ctx<'_>, args: AppArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::App]).await?;
    let app = db::apps::get(&ctx.state.db, args.board_id, args.space_id).await?;
    Ok(json!({
        "source": app.as_ref().map_or("", |app| app.source.as_str()),
        "version": app.as_ref().map_or(0, |app| app.version),
        "how_to_write_one": APP_GUIDE,
        "url": ctx.url(format!("/boards/{}/s/{}", args.board_id, args.space_id)),
    }))
}

#[derive(Deserialize)]
struct SetApp {
    board_id: Uuid,
    space_id: Uuid,
    source: String,
}

async fn set_app(ctx: &Ctx<'_>, args: SetApp) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Spaces)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::App]).await?;
    let version = actions::apps::set(&ctx.actor, args.board_id, args.space_id, &args.source).await?;
    Ok(json!({
        "version": version,
        "url": ctx.url(format!("/boards/{}/s/{}", args.board_id, args.space_id)),
    }))
}

#[derive(Deserialize)]
struct AppDataArgs {
    board_id: Uuid,
    space_id: Uuid,
    #[serde(default)]
    prefix: String,
}

async fn get_app_data(ctx: &Ctx<'_>, args: AppDataArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::App]).await?;
    let entries = db::apps::list(&ctx.state.db, args.board_id, args.space_id, &args.prefix).await?;
    Ok(json!({
        "entries": entries.iter().map(|entry| json!({
            "key": entry.key,
            "value": serde_json::from_str::<Value>(&entry.value).unwrap_or(Value::Null),
            "updated_at": entry.updated_at,
            "updated_by": entry.updated_by.as_ref().and_then(|user| user.username.as_deref()),
        })).collect::<Vec<_>>(),
    }))
}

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
