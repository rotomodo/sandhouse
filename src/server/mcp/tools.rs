//! What MCP clients can do: one `Tool` per action, each with its JSON
//! Schema (what `tools/list` shows) and its handler. Handlers check access
//! first (`Ctx::board`), then do what the app's own server function does,
//! with the same validation, through the same `db` functions, as the
//! token's user: pages they write keep a revision in their name, work items
//! they add notify the board, and so on.
//!
//! A failed call (no access, a bad argument, nothing by that id) is a tool
//! result with `isError`, worded for the assistant to act on; only an
//! unknown tool or broken JSON-RPC is a protocol error.

use chrono::NaiveDate;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{INTERNAL_ERROR, INVALID_PARAMS, RpcError};
use crate::{
    models::{
        board::{Access, Permission},
        page::Page,
        space::{Space, SpaceKind, clean_emoji},
        study::{MAX_BULK, validate_card, validate_deck},
        token::TokenAccess,
        work_item::{Priority, WorkItemInput, WorkItemState},
        inbox::NoticeKind,
    },
    server::{
        db::{self, api_tokens::Bearer},
        state::AppState,
    },
};

/// Why a call didn't go through, for the assistant.
#[derive(Debug)]
enum ToolError {
    /// Something to tell the user or fix and retry.
    Refused(String),
    /// A database error; logged, and reported as an internal error.
    Internal(sqlx::Error),
}

impl From<sqlx::Error> for ToolError {
    fn from(err: sqlx::Error) -> Self {
        ToolError::Internal(err)
    }
}

type ToolResult = Result<Value, ToolError>;

fn refused<T>(message: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError::Refused(message.into()))
}

/// What a tool needs on its board.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Need {
    Read,
    /// A change, which also needs this permission in the app.
    Write(Permission),
}

/// One tool.
struct Tool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    /// Whether it changes anything (left out for read-only tokens).
    writes: bool,
    /// Whether what it changes is hard to take back (it trashes or deletes).
    destructive: bool,
    schema: fn() -> Value,
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "list_boards",
        title: "List boards",
        description: "The boards this token can reach, with your role on each, whether MCP is on there, and what you may do through it.",
        writes: false,
        destructive: false,
        schema: || object(json!({}), &[]),
    },
    Tool {
        name: "get_board",
        title: "Get a board",
        description: "A board's name, description, your role and permissions, its spaces (pages, todo boards, wikis, study) with their ids, and its members.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    Tool {
        name: "search",
        title: "Search a board",
        description: "Finds pages (in pages spaces, wikis and study notes) and work items whose title or text contains the words given, ignoring case.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "query": { "type": "string", "minLength": 1, "description": "Text to look for." } }), &["board_id", "query"]),
    },
    Tool {
        name: "list_pages",
        title: "List pages",
        description: "The pages on a board, or in one space: id, title and parent_id (pages nest), not their text. Use read_page for that.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only pages in this space (a pages space, wiki or study space).") }), &["board_id"]),
    },
    Tool {
        name: "read_page",
        title: "Read a page",
        description: "A page's title and Markdown body.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"]),
    },
    Tool {
        name: "create_page",
        title: "Write a new page",
        description: "Adds a page to a pages space, wiki or study space (as a note), optionally under another page. The body is Markdown; wiki pages link to each other with [[Page title]].",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space to add it to."),
                    "title": { "type": "string", "maxLength": Page::MAX_TITLE },
                    "body": { "type": "string", "maxLength": Page::MAX_BODY, "description": "Markdown." },
                    "parent_id": uuid("A page in the same space to put it under."),
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "update_page",
        title: "Edit a page",
        description: "Changes a page's title, or its body: replaced, or added to the end with mode \"append\". Each edit is kept in the page's history.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "page_id": uuid("The page's id."),
                    "title": { "type": "string", "maxLength": Page::MAX_TITLE },
                    "body": { "type": "string", "maxLength": Page::MAX_BODY, "description": "Markdown." },
                    "mode": { "type": "string", "enum": ["replace", "append"], "default": "replace", "description": "Whether body replaces the page's text or is added after it." },
                }),
                &["board_id", "page_id"],
            )
        },
    },
    Tool {
        name: "trash_page",
        title: "Move a page to the trash",
        description: "Moves a page, with the pages under it, to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"]),
    },
    Tool {
        name: "list_work_items",
        title: "List work items",
        description: "Work items on a board's todo boards (or one of them): number, title, state, priority, assignee, due date. Done and cancelled ones only if asked.",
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
        title: "Get a work item",
        description: "A work item in full, with its Markdown description, by its number (#12 is 12).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "create_work_item",
        title: "Add a work item",
        description: "Adds a work item to a todo board (the board's first, unless space_id says). Assign it by username; the assignee must be on the board.",
        writes: true,
        destructive: false,
        schema: || object(work_item_fields(true), &["board_id", "title"]),
    },
    Tool {
        name: "update_work_item",
        title: "Change a work item",
        description: "Changes any of a work item's title, description, state, priority, assignee (a username, or \"\" for nobody) and due date (YYYY-MM-DD, or \"\" for none).",
        writes: true,
        destructive: false,
        schema: || object(work_item_fields(false), &["board_id", "number"]),
    },
    Tool {
        name: "trash_work_item",
        title: "Move a work item to the trash",
        description: "Moves a work item to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "list_decks",
        title: "List flash card decks",
        description: "The flash card decks in a board's study spaces (or one of them), with how many cards each has.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only this study space.") }), &["board_id"]),
    },
    Tool {
        name: "get_deck",
        title: "Get a deck",
        description: "A flash card deck with all its cards (front and back).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id.") }), &["board_id", "deck_id"]),
    },
    Tool {
        name: "create_deck",
        title: "Make a flash card deck",
        description: "Adds a deck to a study space, with cards if given.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The study space."),
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "cards": cards_schema(),
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "add_cards",
        title: "Add flash cards",
        description: "Adds cards to the end of a deck, in order.",
        writes: true,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id."), "cards": cards_schema() }), &["board_id", "deck_id", "cards"]),
    },
    Tool {
        name: "update_card",
        title: "Change a flash card",
        description: "Gives a card a new front and back.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "card_id": uuid("The card's id."), "front": { "type": "string" }, "back": { "type": "string" } }),
                &["board_id", "card_id", "front", "back"],
            )
        },
    },
    Tool {
        name: "delete_card",
        title: "Delete a flash card",
        description: "Deletes a card for good, with everyone's progress on it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "card_id": uuid("The card's id.") }), &["board_id", "card_id"]),
    },
    Tool {
        name: "create_space",
        title: "Add a space",
        description: "Adds a project space to a board: \"pages\" (nested notes), \"todo\" (a todo board of work items), \"wiki\" or \"study\" (flash cards and notes). Without a title it's named after its kind.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "kind": { "type": "string", "enum": ["pages", "todo", "wiki", "study"] },
                    "title": { "type": "string", "maxLength": Space::MAX_TITLE },
                    "emoji": { "type": "string", "description": "One emoji shown in place of the kind's icon." },
                }),
                &["board_id", "kind"],
            )
        },
    },
    Tool {
        name: "list_meetings",
        title: "List upcoming meetings",
        description: "A board's meetings on now and coming up, soonest first, with their times in UTC.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
];

/// The tools a token can use: all, or for a read-only one, those that only
/// read.
pub(super) fn catalog(bearer: &Bearer) -> Vec<Value> {
    TOOLS
        .iter()
        .filter(|tool| !tool.writes || bearer.access == TokenAccess::Write)
        .map(|tool| {
            json!({
                "name": tool.name,
                "title": tool.title,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "title": tool.title,
                    "readOnlyHint": !tool.writes,
                    "destructiveHint": tool.destructive,
                    "idempotentHint": !tool.writes,
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}

/// Runs `tools/call`.
pub(super) async fn call(state: &AppState, bearer: &Bearer, params: &Value) -> Result<Value, RpcError> {
    let name = params.get("name").and_then(Value::as_str).ok_or_else(|| RpcError::new(INVALID_PARAMS, "which tool?"))?;
    let tool = TOOLS.iter().find(|tool| tool.name == name).ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("no tool {name}")))?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(args) => args.clone(),
    };
    let ctx = Ctx { state, bearer };
    let result = if tool.writes && bearer.access != TokenAccess::Write {
        refused("this token is read only; make one that can write on your SandHouse account page")
    } else {
        run(&ctx, name, &args).await
    };
    match result {
        Ok(data) => {
            if tool.writes {
                tracing::info!(tool = name, user = %bearer.user_id, token = %bearer.token_id, "MCP change");
            }
            let text = serde_json::to_string_pretty(&data).unwrap_or_default();
            let mut result = json!({ "content": [{ "type": "text", "text": text }], "isError": false });
            if data.is_object() {
                result["structuredContent"] = data;
            }
            Ok(result)
        }
        Err(ToolError::Refused(message)) => Ok(json!({ "content": [{ "type": "text", "text": message }], "isError": true })),
        Err(ToolError::Internal(err)) => {
            tracing::error!(tool = name, "MCP tool failed: {err}");
            Err(RpcError::new(INTERNAL_ERROR, "internal error"))
        }
    }
}

async fn run(ctx: &Ctx<'_>, name: &str, args: &Value) -> ToolResult {
    match name {
        "list_boards" => list_boards(ctx).await,
        "get_board" => get_board(ctx, parse(args)?).await,
        "search" => search(ctx, parse(args)?).await,
        "list_pages" => list_pages(ctx, parse(args)?).await,
        "read_page" => read_page(ctx, parse(args)?).await,
        "create_page" => create_page(ctx, parse(args)?).await,
        "update_page" => update_page(ctx, parse(args)?).await,
        "trash_page" => trash_page(ctx, parse(args)?).await,
        "list_work_items" => list_work_items(ctx, parse(args)?).await,
        "get_work_item" => get_work_item(ctx, parse(args)?).await,
        "create_work_item" => create_work_item(ctx, parse(args)?).await,
        "update_work_item" => update_work_item(ctx, parse(args)?).await,
        "trash_work_item" => trash_work_item(ctx, parse(args)?).await,
        "list_decks" => list_decks(ctx, parse(args)?).await,
        "get_deck" => get_deck(ctx, parse(args)?).await,
        "create_deck" => create_deck(ctx, parse(args)?).await,
        "add_cards" => add_cards(ctx, parse(args)?).await,
        "update_card" => update_card(ctx, parse(args)?).await,
        "delete_card" => delete_card(ctx, parse(args)?).await,
        "create_space" => create_space(ctx, parse(args)?).await,
        "list_meetings" => list_meetings(ctx, parse(args)?).await,
        _ => refused(format!("no tool {name}")),
    }
}

fn parse<T: DeserializeOwned>(args: &Value) -> Result<T, ToolError> {
    serde_json::from_value(args.clone()).map_err(|err| ToolError::Refused(format!("bad arguments: {err}")))
}

/// Who's calling, for the checks.
struct Ctx<'a> {
    state: &'a AppState,
    bearer: &'a Bearer,
}

impl Ctx<'_> {
    fn user(&self) -> Uuid {
        self.bearer.user_id
    }

    /// The caller's access to `board`, if the token, the board and their
    /// role all allow `need`; else why not.
    async fn board(&self, board: Uuid, need: Need) -> Result<Access, ToolError> {
        let db = &self.state.db;
        if !self.bearer.allows_board(board) {
            return refused("this token isn't for that board");
        }
        let Some(access) = db::boards::member_access(db, board, self.user()).await? else {
            return refused("no such board, or you aren't on it");
        };
        if db::boards::mcp_enabled(db, board).await? != Some(true) {
            return refused("MCP is off for this board; its owner or an admin can turn it on in the board's Settings, under MCP");
        }
        if !access.can(Permission::McpRead) {
            return refused(format!("your role on this board ({}) doesn't include MCP access", access.role_name));
        }
        if let Need::Write(permission) = need {
            if !access.can(Permission::McpWrite) {
                return refused(format!("your role on this board ({}) can read through MCP but not make changes", access.role_name));
            }
            if !self.bearer.verified {
                return refused("verify your email address on SandHouse before making changes");
            }
            if !access.can(permission) {
                return refused(permission.refusal());
            }
        }
        Ok(access)
    }

    /// A link to something on the site.
    fn url(&self, path: String) -> String {
        format!("{}{path}", self.state.public_url.trim_end_matches('/'))
    }
}

// --- Boards and spaces ----------------------------------------------------

async fn list_boards(ctx: &Ctx<'_>) -> ToolResult {
    let db = &ctx.state.db;
    let mine = db::boards::mine(db, ctx.user()).await?;
    let mut boards = Vec::new();
    for board in mine.boards.iter().filter(|board| ctx.bearer.allows_board(board.id)) {
        let Some(access) = db::boards::member_access(db, board.id, ctx.user()).await? else {
            continue;
        };
        let enabled = db::boards::mcp_enabled(db, board.id).await?.unwrap_or(false);
        let can_read = enabled && access.can(Permission::McpRead);
        let can_write = can_read && access.can(Permission::McpWrite) && ctx.bearer.access == TokenAccess::Write;
        boards.push(json!({
            "id": board.id,
            "name": board.name,
            "your_role": access.role_name,
            "mcp": if enabled { "on" } else { "off" },
            "can_read": can_read,
            "can_write": can_write,
            "url": ctx.url(format!("/boards/{}", board.id)),
        }));
    }
    Ok(json!({ "boards": boards }))
}

#[derive(Deserialize)]
struct BoardArgs {
    board_id: Uuid,
}

async fn get_board(ctx: &Ctx<'_>, args: BoardArgs) -> ToolResult {
    let access = ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let Some(board) = db::boards::find(db, Some(ctx.user()), args.board_id).await? else {
        return refused("no such board");
    };
    let spaces = db::spaces::list(db, args.board_id).await?;
    let members = db::boards::settings(db, args.board_id).await?.map(|settings| settings.members).unwrap_or_default();
    Ok(json!({
        "id": board.id,
        "name": board.name,
        "description": board.description,
        "your_role": access.role_name,
        "your_permissions": access.permissions.to_slugs(),
        "spaces": spaces.iter().map(|space| json!({
            "id": space.id,
            "kind": space.kind.slug(),
            "title": space.title,
            "contents": space.summary(),
        })).collect::<Vec<_>>(),
        "members": members.iter().map(|member| json!({
            "username": member.user.username,
            "role": member.access.role_name,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}", board.id)),
    }))
}

#[derive(Deserialize)]
struct CreateSpace {
    board_id: Uuid,
    kind: String,
    title: Option<String>,
    emoji: Option<String>,
}

async fn create_space(ctx: &Ctx<'_>, args: CreateSpace) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Spaces)).await?;
    let db = &ctx.state.db;
    let Some(kind) = SpaceKind::from_slug(&args.kind) else {
        return refused("kind is one of pages, todo, wiki and study");
    };
    let title = match args.title.as_deref().map(str::trim) {
        None | Some("") => kind.default_title(&db::spaces::list(db, args.board_id).await?),
        Some(title) => title.to_owned(),
    };
    Space::validate_title(&title).map_err(ToolError::Refused)?;
    let emoji = match args.emoji.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(emoji) => Some(clean_emoji(emoji).map_err(ToolError::Refused)?),
    };
    let space = db::spaces::create(db, args.board_id, kind, &title, emoji.as_deref(), ctx.user()).await?;
    Ok(json!({
        "id": space.id,
        "kind": space.kind.slug(),
        "title": space.title,
        "url": ctx.url(format!("/boards/{}/s/{}", args.board_id, space.id)),
    }))
}

/// A live (not trashed) space of the board, of one of `kinds`.
async fn live_space(ctx: &Ctx<'_>, board: Uuid, space: Uuid, kinds: &[SpaceKind]) -> Result<Space, ToolError> {
    match db::spaces::find(&ctx.state.db, board, space).await? {
        Some((space, None)) if kinds.contains(&space.kind) => Ok(space),
        Some((_, Some(_))) => refused("that space is in the trash"),
        Some((space, None)) => refused(format!(
            "that's a {} space; this needs {}",
            space.kind.slug(),
            kinds.iter().map(|kind| kind.slug()).collect::<Vec<_>>().join(" or ")
        )),
        None => refused("no such space on this board"),
    }
}

#[derive(Deserialize)]
struct SearchArgs {
    board_id: Uuid,
    query: String,
}

async fn search(ctx: &Ctx<'_>, args: SearchArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let query = args.query.trim();
    if query.is_empty() {
        return refused("search for something");
    }
    let db = &ctx.state.db;
    let pages = db::pages::search(db, args.board_id, query, 25).await?;
    let items = db::work_items::search(db, args.board_id, query, 25).await?;
    Ok(json!({
        "pages": pages.iter().map(|page| json!({
            "id": page.id,
            "space_id": page.space_id,
            "title": page.title,
            "snippet": page.snippet,
        })).collect::<Vec<_>>(),
        "work_items": items.iter().map(|(number, title, state)| json!({
            "number": number,
            "title": title,
            "state": state.slug(),
        })).collect::<Vec<_>>(),
    }))
}

// --- Pages ------------------------------------------------------------------

#[derive(Deserialize)]
struct ListPages {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_pages(ctx: &Ctx<'_>, args: ListPages) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let pages = db::pages::list(&ctx.state.db, args.board_id).await?;
    let pages: Vec<Value> = pages
        .iter()
        .filter(|page| args.space_id.is_none_or(|space| page.space_id == space))
        .map(|page| {
            json!({
                "id": page.id,
                "space_id": page.space_id,
                "parent_id": page.parent_id,
                "title": page.display_title(),
                "updated_at": page.updated_at,
            })
        })
        .collect();
    Ok(json!({ "pages": pages }))
}

#[derive(Deserialize)]
struct PageArgs {
    board_id: Uuid,
    page_id: Uuid,
}

async fn read_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let Some(page) = db::pages::find(&ctx.state.db, args.board_id, args.page_id).await? else {
        return refused("no such page on this board");
    };
    Ok(page_json(ctx, &page))
}

fn page_json(ctx: &Ctx<'_>, page: &Page) -> Value {
    json!({
        "id": page.id,
        "space_id": page.space_id,
        "parent_id": page.parent_id,
        "title": page.title,
        "body": page.body,
        "updated_at": page.updated_at,
        "updated_by": page.updated_by.as_ref().and_then(|user| user.username.clone()),
        "in_trash": page.trashed_at.is_some(),
        "url": ctx.url(format!("/boards/{}/pages/{}", page.board_id, page.id)),
    })
}

#[derive(Deserialize)]
struct CreatePage {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    #[serde(default)]
    body: String,
    parent_id: Option<Uuid>,
}

async fn create_page(ctx: &Ctx<'_>, args: CreatePage) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Pages, SpaceKind::Wiki, SpaceKind::Study]).await?;
    let title = args.title.trim();
    Page::validate(title, &args.body).map_err(ToolError::Refused)?;
    let Some(id) = db::pages::create(db, args.board_id, args.space_id, args.parent_id, ctx.user(), title).await? else {
        return refused("parent_id isn't a page in that space, or it's in the trash");
    };
    if !args.body.is_empty() {
        db::pages::save(db, args.board_id, id, ctx.user(), title, &args.body).await?;
    }
    let Some(page) = db::pages::find(db, args.board_id, id).await? else {
        return refused("the page vanished as it was made");
    };
    Ok(page_json(ctx, &page))
}

#[derive(Deserialize)]
struct UpdatePage {
    board_id: Uuid,
    page_id: Uuid,
    title: Option<String>,
    body: Option<String>,
    #[serde(default)]
    mode: BodyMode,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum BodyMode {
    #[default]
    Replace,
    Append,
}

async fn update_page(ctx: &Ctx<'_>, args: UpdatePage) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let Some(page) = db::pages::find(db, args.board_id, args.page_id).await? else {
        return refused("no such page on this board");
    };
    if page.trashed_at.is_some() {
        return refused("that page is in the trash; a member can restore it first");
    }
    if args.title.is_none() && args.body.is_none() {
        return refused("give a new title, a body, or both");
    }
    let title = args.title.as_deref().map_or(page.title.as_str(), str::trim).to_owned();
    let body = match (args.body, args.mode) {
        (None, _) => page.body.clone(),
        (Some(body), BodyMode::Replace) => body,
        (Some(more), BodyMode::Append) if page.body.trim().is_empty() => more,
        (Some(more), BodyMode::Append) => format!("{}\n\n{more}", page.body.trim_end()),
    };
    Page::validate(&title, &body).map_err(ToolError::Refused)?;
    if !db::pages::save(db, args.board_id, args.page_id, ctx.user(), &title, &body).await? {
        return refused("that page has been moved to the trash or deleted");
    }
    let Some(page) = db::pages::find(db, args.board_id, args.page_id).await? else {
        return refused("no such page on this board");
    };
    Ok(page_json(ctx, &page))
}

async fn trash_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Delete)).await?;
    if !db::pages::trash(&ctx.state.db, args.board_id, args.page_id, ctx.user()).await? {
        return refused("no such page, or it's in the trash already");
    }
    Ok(json!({ "trashed": args.page_id }))
}

// --- Work items -------------------------------------------------------------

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
        Some(slug) => Some(WorkItemState::from_slug(slug).ok_or_else(|| ToolError::Refused(state_help()))?),
    };
    let spaces: Vec<Uuid> = match args.space_id {
        Some(space) => vec![live_space(ctx, args.board_id, space, &[SpaceKind::Todo]).await?.id],
        None => db::spaces::list(db, args.board_id).await?.into_iter().filter(|s| s.kind == SpaceKind::Todo).map(|s| s.id).collect(),
    };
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
    ctx.board(args.board_id, Need::Read).await?;
    let Some(item) = db::work_items::find(&ctx.state.db, args.board_id, args.number).await? else {
        return refused(format!("no work item #{} on this board", args.number));
    };
    Ok(item_json(ctx, &item))
}

fn item_json(ctx: &Ctx<'_>, item: &crate::models::work_item::WorkItem) -> Value {
    json!({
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
        "url": ctx.url(format!("/boards/{}/items/{}", item.board_id, item.number)),
    })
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
}

/// `fields` applied to `input`.
async fn apply(ctx: &Ctx<'_>, board: Uuid, fields: &WorkItemFields, mut input: WorkItemInput) -> Result<WorkItemInput, ToolError> {
    if let Some(title) = &fields.title {
        input.title = title.clone();
    }
    if let Some(description) = &fields.description {
        input.description = description.clone();
    }
    if let Some(state) = &fields.state {
        input.state = WorkItemState::from_slug(state).ok_or_else(|| ToolError::Refused(state_help()))?;
    }
    if let Some(priority) = &fields.priority {
        input.priority = Priority::from_slug(priority)
            .ok_or_else(|| ToolError::Refused("priority is one of urgent, high, medium, low and none".into()))?;
    }
    if let Some(assignee) = &fields.assignee {
        input.assignee_id = match assignee.trim().trim_start_matches('@') {
            "" => None,
            name => Some(member_named(ctx, board, name).await?),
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
    let input = input.trimmed();
    input.validate().map_err(ToolError::Refused)?;
    Ok(input)
}

/// The member of `board` called `username`.
async fn member_named(ctx: &Ctx<'_>, board: Uuid, username: &str) -> Result<Uuid, ToolError> {
    let members = db::boards::settings(&ctx.state.db, board).await?.map(|settings| settings.members).unwrap_or_default();
    members
        .iter()
        .find(|member| member.user.username.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(username)))
        .map(|member| member.user.id)
        .ok_or_else(|| ToolError::Refused(format!("nobody called {username} is on this board")))
}

async fn create_work_item(ctx: &Ctx<'_>, args: WorkItemFields) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let space = match args.space_id {
        Some(space) => live_space(ctx, args.board_id, space, &[SpaceKind::Todo]).await?.id,
        None => match db::spaces::list(db, args.board_id).await?.into_iter().find(|space| space.kind == SpaceKind::Todo) {
            Some(space) => space.id,
            None => return refused("the board has no todo board yet; add one with create_space (kind \"todo\")"),
        },
    };
    if args.title.as_deref().is_none_or(|title| title.trim().is_empty()) {
        return refused("give the work item a title");
    }
    let input = apply(ctx, args.board_id, &args, WorkItemInput::new(String::new(), WorkItemState::Todo)).await?;
    let Some(number) = db::work_items::create(db, args.board_id, space, ctx.user(), &input).await? else {
        return refused("that todo board is gone or in the trash");
    };
    let Some(item) = db::work_items::find(db, args.board_id, number).await? else {
        return refused("the work item vanished as it was made");
    };
    db::inbox::notify_members(db, args.board_id, NoticeKind::WorkItem, ctx.user(), Some(item.id)).await?;
    Ok(item_json(ctx, &item))
}

async fn update_work_item(ctx: &Ctx<'_>, args: WorkItemFields) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let Some(number) = args.number else {
        return refused("which work item? Give its number");
    };
    let Some(item) = db::work_items::find(db, args.board_id, number).await? else {
        return refused(format!("no work item #{number} on this board"));
    };
    if item.trashed_at.is_some() {
        return refused("that work item is in the trash; a member can restore it first");
    }
    let state_before = item.state;
    let input = apply(ctx, args.board_id, &args, WorkItemInput::from_item(&item)).await?;
    if !db::work_items::update(db, args.board_id, number, &input).await? {
        return refused("that work item is gone or in the trash");
    }
    // A new state puts it on top of its new column, as dragging it there would.
    if input.state != state_before {
        db::work_items::set_state(db, args.board_id, number, input.state).await?;
    }
    let Some(item) = db::work_items::find(db, args.board_id, number).await? else {
        return refused(format!("no work item #{number} on this board"));
    };
    Ok(item_json(ctx, &item))
}

async fn trash_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Delete)).await?;
    if !db::work_items::trash(&ctx.state.db, args.board_id, args.number, ctx.user()).await? {
        return refused(format!("no work item #{}, or it's in the trash already", args.number));
    }
    Ok(json!({ "trashed": args.number }))
}

fn state_help() -> String {
    let states: Vec<&str> = WorkItemState::ALL.iter().map(|state| state.slug()).collect();
    format!("state is one of {}", states.join(", "))
}

// --- Study --------------------------------------------------------------------

#[derive(Deserialize)]
struct ListDecks {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_decks(ctx: &Ctx<'_>, args: ListDecks) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces: Vec<Uuid> = match args.space_id {
        Some(space) => vec![live_space(ctx, args.board_id, space, &[SpaceKind::Study]).await?.id],
        None => db::spaces::list(db, args.board_id).await?.into_iter().filter(|s| s.kind == SpaceKind::Study).map(|s| s.id).collect(),
    };
    let mut decks = Vec::new();
    for space in spaces {
        for deck in db::study::decks(db, args.board_id, space, ctx.user()).await? {
            decks.push(json!({
                "id": deck.id,
                "space_id": deck.space_id,
                "title": deck.title,
                "description": deck.description,
                "cards": deck.cards,
            }));
        }
    }
    Ok(json!({ "decks": decks }))
}

#[derive(Deserialize)]
struct DeckArgs {
    board_id: Uuid,
    deck_id: Uuid,
}

async fn get_deck(ctx: &Ctx<'_>, args: DeckArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let Some(deck) = db::study::deck(&ctx.state.db, args.board_id, args.deck_id, ctx.user()).await? else {
        return refused("no such deck on this board");
    };
    Ok(json!({
        "id": deck.id,
        "space_id": deck.space_id,
        "title": deck.title,
        "description": deck.description,
        "in_trash": deck.trashed_at.is_some(),
        "cards": deck.cards.iter().map(|card| json!({ "id": card.id, "front": card.front, "back": card.back })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/decks/{}", deck.board_id, deck.id)),
    }))
}

#[derive(Deserialize)]
struct CardInput {
    front: String,
    back: String,
}

/// Cards trimmed and checked, at most `MAX_BULK` at once.
fn checked_cards(cards: &[CardInput]) -> Result<Vec<(String, String)>, ToolError> {
    if cards.len() > MAX_BULK {
        return refused(format!("add at most {MAX_BULK} cards at a time"));
    }
    cards
        .iter()
        .enumerate()
        .map(|(i, card)| {
            let (front, back) = (card.front.trim().to_owned(), card.back.trim().to_owned());
            validate_card(&front, &back).map_err(|err| ToolError::Refused(format!("card {}: {err}", i + 1)))?;
            Ok((front, back))
        })
        .collect()
}

#[derive(Deserialize)]
struct CreateDeck {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    cards: Vec<CardInput>,
}

async fn create_deck(ctx: &Ctx<'_>, args: CreateDeck) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Study]).await?;
    let (title, description) = (args.title.trim(), args.description.trim());
    validate_deck(title, description).map_err(ToolError::Refused)?;
    let cards = checked_cards(&args.cards)?;
    let Some(deck) = db::study::create_deck(db, args.board_id, args.space_id, ctx.user(), title, description).await? else {
        return refused("that study space is gone or in the trash");
    };
    if !cards.is_empty() {
        db::study::add_cards(db, args.board_id, deck, ctx.user(), &cards).await?;
    }
    get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: deck }).await
}

#[derive(Deserialize)]
struct AddCards {
    board_id: Uuid,
    deck_id: Uuid,
    cards: Vec<CardInput>,
}

async fn add_cards(ctx: &Ctx<'_>, args: AddCards) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let cards = checked_cards(&args.cards)?;
    if cards.is_empty() {
        return refused("give at least one card");
    }
    let Some(added) = db::study::add_cards(&ctx.state.db, args.board_id, args.deck_id, ctx.user(), &cards).await? else {
        return refused("no such deck, or it's in the trash");
    };
    Ok(json!({ "added": added.iter().map(|card| json!({ "id": card.id, "front": card.front, "back": card.back })).collect::<Vec<_>>() }))
}

#[derive(Deserialize)]
struct UpdateCard {
    board_id: Uuid,
    card_id: Uuid,
    front: String,
    back: String,
}

async fn update_card(ctx: &Ctx<'_>, args: UpdateCard) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Edit)).await?;
    let (front, back) = (args.front.trim(), args.back.trim());
    validate_card(front, back).map_err(ToolError::Refused)?;
    if !db::study::update_card(&ctx.state.db, args.board_id, args.card_id, front, back).await? {
        return refused("no such card, or its deck is in the trash");
    }
    Ok(json!({ "id": args.card_id, "front": front, "back": back }))
}

#[derive(Deserialize)]
struct CardArgs {
    board_id: Uuid,
    card_id: Uuid,
}

async fn delete_card(ctx: &Ctx<'_>, args: CardArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Write(Permission::Delete)).await?;
    if !db::study::delete_card(&ctx.state.db, args.board_id, args.card_id).await? {
        return refused("no such card, or its deck is in the trash");
    }
    Ok(json!({ "deleted": args.card_id }))
}

// --- Meetings -----------------------------------------------------------------

async fn list_meetings(ctx: &Ctx<'_>, args: BoardArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let upcoming = db::meetings::upcoming(&ctx.state.db, args.board_id, 25).await?;
    let occurrences: Vec<Value> = upcoming
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let meeting = upcoming.meeting(occurrence.meeting_id)?;
            Some(json!({
                "meeting_id": meeting.id,
                "title": meeting.title,
                "notes": meeting.notes,
                "starts_at": occurrence.occurs_at,
                "duration_minutes": meeting.duration_minutes,
                "time_zone": meeting.time_zone,
                "repeats": meeting.repeat.slug(),
                "going": occurrence.rsvps.iter()
                    .filter(|rsvp| rsvp.answer == crate::models::meeting::Answer::Going)
                    .filter_map(|rsvp| rsvp.user.username.clone())
                    .collect::<Vec<_>>(),
            }))
        })
        .collect();
    Ok(json!({ "meetings": occurrences }))
}

// --- Schemas ------------------------------------------------------------------

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn uuid(description: &str) -> Value {
    json!({ "type": "string", "format": "uuid", "description": description })
}

fn board_id() -> Value {
    uuid("The board's id, from list_boards.")
}

fn space_id(description: &str) -> Value {
    uuid(&format!("{description} Space ids come from get_board."))
}

fn number_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "The work item's number: #12 is 12." })
}

fn state_schema() -> Value {
    json!({ "type": "string", "enum": WorkItemState::ALL.iter().map(|state| state.slug()).collect::<Vec<_>>() })
}

fn cards_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_BULK,
        "items": object(json!({ "front": { "type": "string" }, "back": { "type": "string" } }), &["front", "back"]),
    })
}

fn work_item_fields(new: bool) -> Value {
    let mut fields = json!({
        "board_id": board_id(),
        "title": { "type": "string", "maxLength": WorkItemInput::MAX_TITLE },
        "description": { "type": "string", "maxLength": WorkItemInput::MAX_DESCRIPTION, "description": "Markdown." },
        "state": state_schema(),
        "priority": { "type": "string", "enum": Priority::ALL.iter().map(|priority| priority.slug()).collect::<Vec<_>>() },
        "assignee": { "type": "string", "description": "A board member's username; \"\" for nobody." },
        "due_on": { "type": "string", "description": "YYYY-MM-DD; \"\" for no due date." },
    });
    if new {
        fields["space_id"] = space_id("The todo board to add it to; the board's first if left out.");
    } else {
        fields["number"] = number_schema();
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bearer(access: TokenAccess) -> Bearer {
        Bearer { token_id: Uuid::nil(), user_id: Uuid::nil(), access, boards: None, verified: true }
    }

    #[test]
    fn read_only_tokens_see_only_tools_that_read() {
        let all = catalog(&bearer(TokenAccess::Write));
        let read = catalog(&bearer(TokenAccess::Read));
        assert_eq!(all.len(), TOOLS.len());
        assert!(read.len() < all.len());
        assert!(read.iter().all(|tool| tool["annotations"]["readOnlyHint"] == true));
    }

    #[test]
    fn every_tool_has_a_unique_name_and_an_object_schema() {
        let mut names: Vec<&str> = TOOLS.iter().map(|tool| tool.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TOOLS.len());
        for tool in TOOLS {
            let schema = (tool.schema)();
            assert_eq!(schema["type"], "object", "{}", tool.name);
            for required in schema["required"].as_array().unwrap() {
                assert!(schema["properties"].get(required.as_str().unwrap()).is_some(), "{}: {required}", tool.name);
            }
        }
    }

    #[test]
    fn bad_arguments_say_what_is_wrong() {
        let err = parse::<PageArgs>(&json!({ "board_id": "nope" })).err().unwrap();
        assert!(matches!(err, ToolError::Refused(message) if message.starts_with("bad arguments")));
    }
}
