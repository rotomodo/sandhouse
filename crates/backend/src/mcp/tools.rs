//! What MCP clients can do: one `Tool` per action, each with its JSON
//! Schema (what `tools/list` shows) and its handler. A handler that changes
//! something calls the same `server::actions` function the app's server
//! function does, as the token's user (`Ctx::actor`): the same checks,
//! validation and `db` calls, so pages they write keep a revision in their
//! name, work items they add notify the board, and so on. Around it, the
//! handler does what only assistants need: arguments by username or slug,
//! partial edits, clearer refusals for the wrong kind of space. Reads check
//! access (`Ctx::board`, `Ctx::within`) and answer in a shape made for
//! assistants.
//!
//! A failed call (no access, a bad argument, nothing by that id) is a tool
//! result with `isError`, worded for the assistant to act on; only an
//! unknown tool or broken JSON-RPC is a protocol error.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use futures_util::future::BoxFuture;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{INTERNAL_ERROR, INVALID_PARAMS, RpcError};
use models::{
    app::MAX_SOURCE,
    board::{Access, Permission},
    diagram::{
        Arrow, DiagramDoc, Edge, End, MAX_EDGES, MAX_SHAPES, MAX_TITLE as MAX_DIAGRAM_TITLE, Routing, Saved, Shape, ShapeKind,
        TextSize, validate_title as validate_diagram_title,
    },
    page::{Page, Saved as PageSaved},
    slides::{
        MAX_SLIDE_TITLE, MAX_SLIDES, MAX_TEXT as MAX_SLIDE_TEXT, MAX_TITLE as MAX_PRESENTATION_TITLE, Saved as SlidesSaved, Slide,
        SlideDoc, SlideLayout, SlideTheme, validate_title as validate_presentation_title,
    },
    slug::Slugged,
    space::{Space, SpaceKind},
    study::{CardInput as StudyCard, MAX_BACK, MAX_BULK, MAX_FRONT, validate_card},
    token::TokenAccess,
    work_item::{Priority, WorkItemInput, WorkItemState},
};
use crate::{
    actions::{self, ActionError, Actor, Need},
    db::{self, api_tokens::Bearer, spaces::{Holder, Sight}},
    state::AppState,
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

/// An action's refusal, as worded for MCP (`Actor::say`), is the
/// assistant's to act on; a database error stays internal.
impl From<ActionError> for ToolError {
    fn from(err: ActionError) -> Self {
        match err {
            ActionError::Internal(err) => ToolError::Internal(err),
            ActionError::BadRequest(message) => ToolError::Refused(message),
            ActionError::NotFound(message) | ActionError::Forbidden(message) | ActionError::TooMany(message) => {
                ToolError::Refused(message.into_owned())
            }
        }
    }
}

type ToolResult = Result<Value, ToolError>;

fn refused<T>(message: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError::Refused(message.into()))
}

/// Runs a tool: its arguments parsed, its checks, the change, the answer.
type Handler = for<'a> fn(&'a Ctx<'a>, &'a Value) -> BoxFuture<'a, ToolResult>;

/// The `Handler` for `tool`, an `async fn(&Ctx, Args) -> ToolResult` taking
/// its arguments as `Args`, or with `no_args`, an `async fn(&Ctx)` that
/// takes none (and ignores any it's given).
macro_rules! handler {
    ($tool:ident) => {
        |ctx, args| Box::pin(async move { $tool(ctx, $crate::mcp::tools::parse(args)?).await })
    };
    ($tool:ident, no_args) => {
        |ctx, _| Box::pin($tool(ctx))
    };
}

// Each area's tools beyond the first ones below, in a file of their own.
mod board;
mod docs;
mod images;
mod latex;
mod meetings;
mod pages;
mod subitems;

/// Every tool: the first ones (`TOOLS`), then each area's.
const GROUPS: &[&[Tool]] = &[
    TOOLS,
    pages::TOOLS,
    docs::TOOLS,
    board::TOOLS,
    subitems::TOOLS,
    meetings::TOOLS,
    images::TOOLS,
    latex::TOOLS,
];

fn all_tools() -> impl Iterator<Item = &'static Tool> {
    GROUPS.iter().flat_map(|group| group.iter())
}

/// One tool.
struct Tool {
    name: &'static str,
    run: Handler,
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
        run: handler!(list_boards, no_args),
        title: "List boards",
        description: "The boards this token can reach, with your role on each, whether MCP is on there, and what you may do through it (and if not, why).",
        writes: false,
        destructive: false,
        schema: || object(json!({}), &[]),
    },
    Tool {
        name: "get_board",
        run: handler!(get_board),
        title: "Get a board",
        description: "A board's name, description, your role and permissions, its spaces (pages, todo boards, wikis, study, diagrams, slides, custom apps, LaTeX) with their ids, and its members.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    Tool {
        name: "search",
        run: handler!(search),
        title: "Search a board",
        description: "Finds pages (in pages spaces, wikis and study notes) and work items whose title or text contains the words given, ignoring case.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "query": { "type": "string", "minLength": 1, "description": "Text to look for." } }), &["board_id", "query"]),
    },
    Tool {
        name: "list_pages",
        run: handler!(list_pages),
        title: "List pages",
        description: "The pages on a board, or in one space: id, title and parent_id (pages nest), not their text. Use read_page for that. \
Pages with is_template true are templates: create_page makes new pages from them with `template`.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only pages in this space (a pages space, wiki or study space).") }), &["board_id"]),
    },
    Tool {
        name: "read_page",
        run: handler!(read_page),
        title: "Read a page",
        description: "A page's title and Markdown body.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"]),
    },
    Tool {
        name: "create_page",
        run: handler!(create_page),
        title: "Write a new page",
        description: "Adds a page to a pages space, wiki or study space (as a note), optionally under another page. The body is Markdown; wiki pages link to each other with [[Page title]]. \
Link to anything on the board by id with [](item:<kind>/<id>), kind one of page, work-item, diagram, slides or deck: it shows that thing's title as it is now, to whoever may see it (put words in the brackets to show those instead). \
To show it in place instead (a diagram's drawing, a presentation's first slide), embed it: ![](item:<kind>/<id>) on a line of its own. \
With `template` (a page's id, usually one list_pages marks is_template), the page is made from that page instead: a copy of it and the pages under it, \
{{date}}, {{time}} (UTC) and {{me}} in them filled in; a title or body given replaces the template's, and emoji and parent_id still apply.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space to add it to."),
                    "title": { "type": "string", "maxLength": Page::MAX_TITLE, "description": "Required unless there's a template." },
                    "template": uuid("A page to make this one from (see list_pages' is_template), on the same board."),
                    "body": { "type": "string", "maxLength": Page::MAX_BODY, "description": "Markdown." },
                    "emoji": { "type": "string", "description": "One emoji, shown as the page's icon in place of the page icon." },
                    "parent_id": uuid("A page in the same space to put it under."),
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "update_page",
        run: handler!(update_page),
        title: "Edit a page",
        description: "Changes a page's title, its icon, whether it's a template, or its body: replaced, or added to the end with mode \"append\". Each edit to the title or body is kept in the page's history. \
A title change or an append goes onto the page as it is when saved, so it never undoes anyone's typing. With `version` from read_page, it's refused if someone has saved since: read it again and retry.",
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
                    "emoji": { "type": "string", "description": "One emoji for the page's icon, or \"\" for the usual page icon." },
                    "is_template": { "type": "boolean", "description": "Make it a template (new pages can be made from it), or stop it being one." },
                    "version": { "type": "integer", "description": "The version read_page gave; leave out to edit whatever's there." },
                }),
                &["board_id", "page_id"],
            )
        },
    },
    Tool {
        name: "trash_page",
        run: handler!(trash_page),
        title: "Move a page to the trash",
        description: "Moves a page, with the pages under it, to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"]),
    },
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
        description: "A work item in full, with its Markdown description and its sub-items (checklist steps, with their ids), by its number (#12 is 12).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "number": number_schema() }), &["board_id", "number"]),
    },
    Tool {
        name: "create_work_item",
        run: handler!(create_work_item),
        title: "Add a work item",
        description: "Adds a work item to a todo board (the board's first, unless space_id says). Assign it by username; the assignee must be on the board.",
        writes: true,
        destructive: false,
        schema: || object(work_item_fields(true), &["board_id", "title"]),
    },
    Tool {
        name: "update_work_item",
        run: handler!(update_work_item),
        title: "Change a work item",
        description: "Changes any of a work item's title, description, state, priority, assignee (a username, or \"\" for nobody) and due date (YYYY-MM-DD, or \"\" for none).",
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
        name: "list_decks",
        run: handler!(list_decks),
        title: "List flash card decks",
        description: "The flash card decks in a board's study spaces (or one of them), with how many cards each has.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only this study space.") }), &["board_id"]),
    },
    Tool {
        name: "get_deck",
        run: handler!(get_deck),
        title: "Get a deck",
        description: "A flash card deck with all its cards (front and back).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id.") }), &["board_id", "deck_id"]),
    },
    Tool {
        name: "create_deck",
        run: handler!(create_deck),
        title: "Make a flash card deck",
        description: "Adds a deck to a study space, with cards if given. Each side of a card is Markdown (lists, `code`, $math$).",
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
        run: handler!(add_cards),
        title: "Add flash cards",
        description: "Adds cards to the end of a deck, in order. Each side is Markdown (lists, `code`, $math$).",
        writes: true,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id."), "cards": cards_schema() }), &["board_id", "deck_id", "cards"]),
    },
    Tool {
        name: "update_card",
        run: handler!(update_card),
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
        run: handler!(delete_card),
        title: "Delete a flash card",
        description: "Deletes a card for good, with everyone's progress on it.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "card_id": uuid("The card's id.") }), &["board_id", "card_id"]),
    },
    Tool {
        name: "create_space",
        run: handler!(create_space),
        title: "Add a space",
        description: "Adds a project space to a board: \"pages\" (nested notes), \"todo\" (a todo board of work items), \"wiki\" (starts with a Home page, where it opens), \"study\" (flash cards and notes), \"diagram\" (boxes and arrows), \"slides\" (presentations), \"app\" (a custom app; write it with set_app) or \"latex\" (LaTeX documents compiled to PDF, with a shared library of references). Without a title it's named after its kind. A private one is only yours: nobody else on the board sees it.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "kind": enum_schema::<SpaceKind>(),
                    "title": { "type": "string", "maxLength": Space::MAX_TITLE },
                    "emoji": { "type": "string", "description": "One emoji shown in place of the kind's icon." },
                    "private": { "type": "boolean", "description": "Only you see it; any member can add one. Default false (shared with the board)." },
                }),
                &["board_id", "kind"],
            )
        },
    },
    Tool {
        name: "list_meetings",
        run: handler!(list_meetings),
        title: "List upcoming meetings",
        description: "A board's meetings on now and coming up, soonest first, with their times in UTC.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    // App spaces.
    Tool {
        name: "get_app",
        run: handler!(get_app),
        title: "Read a custom app",
        description: "The HTML of an app space's custom app (empty if nobody has written it yet), with how to write one.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("The app space.") }), &["board_id", "space_id"]),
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
    // Diagram spaces.
    Tool {
        name: "list_diagrams",
        run: handler!(list_diagrams),
        title: "List diagrams",
        description: "The diagrams on a board, or in one diagram space: id, title, and how many shapes and arrows each has.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only diagrams in this diagram space.") }), &["board_id"]),
    },
    Tool {
        name: "get_diagram",
        run: handler!(get_diagram),
        title: "Read a diagram",
        description: "A diagram's shapes and arrows, in the same form update_diagram takes, and its version.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "diagram_id": uuid("The diagram's id.") }), &["board_id", "diagram_id"]),
    },
    Tool {
        name: "create_diagram",
        run: handler!(create_diagram),
        title: "Draw a new diagram",
        description: DIAGRAM_GUIDE,
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The diagram space to add it to (make one with create_space, kind \"diagram\")."),
                    "title": { "type": "string", "maxLength": MAX_DIAGRAM_TITLE },
                    "shapes": shapes_schema(),
                    "edges": edges_schema(),
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "update_diagram",
        run: handler!(update_diagram),
        title: "Redraw a diagram",
        description: "Replaces a diagram's shapes and arrows with those given (read it with get_diagram first and send it back changed; same form as create_diagram). \
With `version` from get_diagram, it's refused if someone has saved since, so you don't undo their changes: read it again and retry.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "diagram_id": uuid("The diagram's id."),
                    "version": { "type": "integer", "description": "The version get_diagram gave; leave out to save over whatever's there." },
                    "title": { "type": "string", "maxLength": MAX_DIAGRAM_TITLE, "description": "A new title, if it needs one." },
                    "shapes": shapes_schema(),
                    "edges": edges_schema(),
                }),
                &["board_id", "diagram_id", "shapes", "edges"],
            )
        },
    },
    // Slide spaces.
    Tool {
        name: "list_presentations",
        run: handler!(list_presentations),
        title: "List presentations",
        description: "The presentations on a board, or in one slide space: id, title, theme and how many slides each has.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only presentations in this slide space.") }), &["board_id"]),
    },
    Tool {
        name: "get_presentation",
        run: handler!(get_presentation),
        title: "Read a presentation",
        description: "A presentation's theme and slides (layout, title, Markdown, speaker notes), in the same form update_presentation takes, and its version.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "presentation_id": uuid("The presentation's id.") }), &["board_id", "presentation_id"]),
    },
    Tool {
        name: "create_presentation",
        run: handler!(create_presentation),
        title: "Make a new presentation",
        description: PRESENTATION_GUIDE,
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The slide space to add it to (make one with create_space, kind \"slides\")."),
                    "title": { "type": "string", "maxLength": MAX_PRESENTATION_TITLE },
                    "theme": enum_schema::<SlideTheme>(),
                    "slides": slides_schema(),
                }),
                &["board_id", "space_id", "title", "slides"],
            )
        },
    },
    Tool {
        name: "update_presentation",
        run: handler!(update_presentation),
        title: "Rewrite a presentation",
        description: "Replaces a presentation's slides with those given (read it with get_presentation first and send it back changed; same form as create_presentation). \
Keep each slide's id to keep it the same slide (people following a live presentation stay on it); a slide without one is new. \
With `version` from get_presentation, it's refused if someone has saved since, so you don't undo their changes: read it again and retry.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "presentation_id": uuid("The presentation's id."),
                    "version": { "type": "integer", "description": "The version get_presentation gave; leave out to save over whatever's there." },
                    "title": { "type": "string", "maxLength": MAX_PRESENTATION_TITLE, "description": "A new title, if it needs one." },
                    "theme": enum_schema::<SlideTheme>(),
                    "slides": slides_schema(),
                }),
                &["board_id", "presentation_id", "slides"],
            )
        },
    },
];

/// The tools a token can use: all, or for a read-only one, those that only
/// read.
pub(super) fn catalog(bearer: &Bearer) -> Vec<Value> {
    all_tools()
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
    let tool = all_tools().find(|tool| tool.name == name).ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("no tool {name}")))?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(args) => args.clone(),
    };
    let ctx = Ctx { state, bearer, actor: Actor::mcp(state, bearer) };
    let result = if tool.writes && bearer.access != TokenAccess::Write {
        refused("this token is read only; make one that can write on your SandHouse account page")
    } else {
        (tool.run)(&ctx, &args).await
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

fn parse<T: DeserializeOwned>(args: &Value) -> Result<T, ToolError> {
    serde_json::from_value(args.clone()).map_err(|err| ToolError::Refused(format!("bad arguments: {err}")))
}

/// Who's calling, for the checks.
struct Ctx<'a> {
    state: &'a AppState,
    bearer: &'a Bearer,
    /// The caller, for actions and access checks (docs/guides/mcp.md#who-may-do-what).
    /// It remembers what the checks looked up, so a tool that checks
    /// before its own steps and then calls an action looks once.
    actor: Actor<'a>,
}

impl Ctx<'_> {
    fn user(&self) -> Uuid {
        self.bearer.user_id
    }

    /// The caller's access to `board`, if the token, the board and their
    /// role all allow `need`; else why not.
    async fn board(&self, board: Uuid, need: Need) -> Result<Access, ToolError> {
        Ok(self.actor.board(board, need).await?)
    }

    /// `board`, for something in a space (`thing`): in someone else's
    /// private space it's as if it weren't there, and in your own, your
    /// role's permissions don't limit you (MCP's own still do).
    async fn within(&self, board: Uuid, thing: Holder, need: Need) -> Result<Access, ToolError> {
        Ok(self.actor.within(board, thing, need).await?)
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
        // The same checks `Actor::allow` makes on each write, so this never
        // promises a change the write then refuses.
        let can_write = can_read
            && access.can(Permission::McpWrite)
            && ctx.bearer.access == TokenAccess::Write
            && ctx.bearer.verified;
        // Why not, since each needs a different fix.
        let cant_write_because = if !enabled {
            Some("MCP is off for this board (its owner or an admin turns it on in the board's Settings, under MCP)")
        } else if !access.can(Permission::McpRead) {
            Some("your role on this board doesn't include MCP access")
        } else if ctx.bearer.access != TokenAccess::Write {
            Some("this connection is read only (reconnect with write access)")
        } else if !access.can(Permission::McpWrite) {
            Some("your role on this board can read through MCP but not make changes")
        } else if !ctx.bearer.verified {
            Some("verify your email address on SandHouse before making changes")
        } else {
            None
        };
        boards.push(json!({
            "id": board.id,
            "name": board.name,
            "your_role": access.role_name,
            "mcp": if enabled { "on" } else { "off" },
            "can_read": can_read,
            "can_write": can_write,
            "cant_write_because": cant_write_because,
            "url": ctx.url(format!("/boards/{}", board.id)),
        }));
    }
    let connection = if ctx.bearer.access == TokenAccess::Write { "read and write" } else { "read only" };
    Ok(json!({ "connection": connection, "boards": boards }))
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
    let spaces = db::spaces::list(db, args.board_id, ctx.user()).await?;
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
            "private": space.private,
            "visibility": space.visibility().slug(),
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
    #[serde(default)]
    private: bool,
}

async fn create_space(ctx: &Ctx<'_>, args: CreateSpace) -> ToolResult {
    // A private one is the caller's own, so their role needn't allow it.
    // Checked before the kind, as ever; the action's own check is then free.
    let access = ctx.actor.reach(args.board_id).await?;
    ctx.actor.allow(access, Need::Write(Permission::Spaces), args.private)?;
    let Some(kind) = SpaceKind::from_slug(&args.kind) else {
        return refused(one_of::<SpaceKind>("kind"));
    };
    let title = args.title.unwrap_or_default();
    let space = actions::spaces::create(&ctx.actor, args.board_id, kind, &title, args.emoji, args.private).await?;
    Ok(json!({
        "id": space.id,
        "kind": space.kind.slug(),
        "title": space.title,
        "private": space.private,
        "url": ctx.url(format!("/boards/{}/s/{}", args.board_id, space.id)),
    }))
}

/// A live (not trashed) space of the board, of one of `kinds`.
async fn live_space(ctx: &Ctx<'_>, board: Uuid, space: Uuid, kinds: &[SpaceKind]) -> Result<Space, ToolError> {
    match db::spaces::find(&ctx.state.db, board, space).await? {
        Some(_) if ctx.actor.sight(board, Holder::Space(space)).await? == Sight::Hidden => {
            refused("no such space on this board")
        }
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

/// The spaces a tool looks in: `space` if given (a live one of `kind`),
/// else every space of `kind` on the board the caller can see.
async fn spaces_of(ctx: &Ctx<'_>, board: Uuid, space: Option<Uuid>, kind: SpaceKind) -> Result<Vec<Uuid>, ToolError> {
    Ok(match space {
        Some(space) => vec![live_space(ctx, board, space, &[kind]).await?.id],
        None => db::spaces::list(&ctx.state.db, board, ctx.user()).await?.into_iter().filter(|s| s.kind == kind).map(|s| s.id).collect(),
    })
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
    let pages = db::pages::search(db, args.board_id, ctx.user(), query, 25).await?;
    let items = db::work_items::search(db, args.board_id, ctx.user(), query, 25).await?;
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
    let pages = db::pages::list(&ctx.state.db, args.board_id, ctx.user()).await?;
    let pages: Vec<Value> = pages
        .iter()
        .filter(|page| args.space_id.is_none_or(|space| page.space_id == space))
        .map(|page| {
            json!({
                "id": page.id,
                "space_id": page.space_id,
                "parent_id": page.parent_id,
                "title": page.display_title(),
                "emoji": page.emoji,
                "is_template": page.is_template,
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
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Read).await?;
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
        "emoji": page.emoji,
        "is_template": page.is_template,
        // Its own limit on who sees it (`set_page_visibility`): none,
        // private, members or board.
        "limit": page.limit.map_or("none", |limit| match limit {
            models::page::PageLimit::Private => "private",
            models::page::PageLimit::Members => "members",
            models::page::PageLimit::Board => "board",
        }),
        "body": page.body,
        "updated_at": page.updated_at,
        "updated_by": page.updated_by.as_ref().and_then(|user| user.username.clone()),
        "in_trash": page.trashed_at.is_some(),
        "version": page.version,
        "url": ctx.url(format!("/boards/{}/pages/{}", page.board_id, page.id)),
    })
}

#[derive(Deserialize)]
struct CreatePage {
    board_id: Uuid,
    space_id: Uuid,
    title: Option<String>,
    body: Option<String>,
    emoji: Option<String>,
    parent_id: Option<Uuid>,
    template: Option<Uuid>,
}

async fn create_page(ctx: &Ctx<'_>, args: CreatePage) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Pages, SpaceKind::Wiki, SpaceKind::Study]).await?;
    let id = match args.template {
        Some(template) => {
            let id = actions::pages::create_from_template(&ctx.actor, args.board_id, template, args.space_id, args.parent_id, None)
                .await?;
            // What was given goes over the template's.
            if args.title.is_some() || args.body.is_some() {
                let Some(page) = db::pages::find(&ctx.state.db, args.board_id, id).await? else {
                    return refused("the page vanished as it was made");
                };
                let title = args.title.as_deref().unwrap_or(&page.title);
                let body = args.body.as_deref().unwrap_or(&page.body);
                actions::pages::save(&ctx.actor, args.board_id, id, None, title, body).await?;
            }
            id
        }
        None => {
            let Some(title) = args.title.as_deref() else {
                return refused("give the page a title, or a template to make it from");
            };
            let body = args.body.as_deref().unwrap_or_default();
            actions::pages::create(&ctx.actor, args.board_id, args.space_id, args.parent_id, title, body).await?
        }
    };
    if args.emoji.as_deref().is_some_and(|emoji| !emoji.trim().is_empty()) {
        actions::pages::set_emoji(&ctx.actor, args.board_id, id, args.emoji.as_deref()).await?;
    }
    let Some(page) = db::pages::find(&ctx.state.db, args.board_id, id).await? else {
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
    version: Option<i32>,
    /// `""` for the usual page icon.
    emoji: Option<String>,
    is_template: Option<bool>,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum BodyMode {
    #[default]
    Replace,
    Append,
}

/// A partial edit or an append, made whole and saved by the app's action
/// over the version it was made from. If someone saved in between, it's
/// made again from theirs (or, given `version`, refused).
async fn update_page(ctx: &Ctx<'_>, args: UpdatePage) -> ToolResult {
    /// How many times someone else's save gets in first before giving up.
    const TRIES: usize = 3;
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Write(Permission::Edit)).await?;
    if args.title.is_none() && args.body.is_none() && args.emoji.is_none() && args.is_template.is_none() {
        return refused("give a new title, an emoji, is_template, a body, or any of them");
    }
    // The icon and being a template aren't part of the page's text: set on
    // their own, first, so a bad icon changes nothing.
    if let Some(emoji) = &args.emoji {
        actions::pages::set_emoji(&ctx.actor, args.board_id, args.page_id, Some(emoji)).await?;
    }
    if let Some(template) = args.is_template {
        actions::pages::set_template(&ctx.actor, args.board_id, args.page_id, template).await?;
    }
    if args.title.is_none() && args.body.is_none() {
        let Some(page) = db::pages::find(&ctx.state.db, args.board_id, args.page_id).await? else {
            return refused("no such page on this board");
        };
        return Ok(page_json(ctx, &page));
    }
    let changed_since = |version: i32| format!("someone has saved this page since version {version}; read it again and retry");
    for _ in 0..TRIES {
        let Some(page) = db::pages::find(&ctx.state.db, args.board_id, args.page_id).await? else {
            return refused("no such page on this board");
        };
        if page.trashed_at.is_some() {
            return refused("that page is in the trash; a member can restore it first");
        }
        if let Some(version) = args.version
            && version != page.version
        {
            return refused(changed_since(version));
        }
        let title = args.title.as_deref().map_or(page.title.as_str(), str::trim).to_owned();
        let body = match (&args.body, &args.mode) {
            (None, _) => page.body.clone(),
            (Some(body), BodyMode::Replace) => body.clone(),
            (Some(more), BodyMode::Append) if page.body.trim().is_empty() => more.clone(),
            (Some(more), BodyMode::Append) => format!("{}\n\n{more}", page.body.trim_end()),
        };
        match actions::pages::save(&ctx.actor, args.board_id, args.page_id, Some(page.version), &title, &body).await? {
            PageSaved::Saved { page } => return Ok(page_json(ctx, &page)),
            PageSaved::Behind { .. } => {
                if let Some(version) = args.version {
                    return refused(changed_since(version));
                }
            }
        }
    }
    refused("the page keeps changing as people edit it; try again in a moment")
}

async fn trash_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    actions::pages::trash(&ctx.actor, args.board_id, args.page_id).await?;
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
        Some(slug) => Some(WorkItemState::from_slug(slug).ok_or_else(|| ToolError::Refused(one_of::<WorkItemState>("state")))?),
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
    let Some(item) = db::work_items::find(&ctx.state.db, args.board_id, args.number).await? else {
        return refused(format!("no work item #{} on this board", args.number));
    };
    let mut found = item_json(ctx, &item);
    let list = db::subitems::list(&ctx.state.db, args.board_id, args.number).await?;
    found["subitems"] = subitems::subitems_json(&list);
    Ok(found)
}

fn item_json(ctx: &Ctx<'_>, item: &models::work_item::WorkItem) -> Value {
    json!({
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

/// `fields` applied to `input` (which the action then trims and checks).
async fn apply(ctx: &Ctx<'_>, board: Uuid, fields: &WorkItemFields, mut input: WorkItemInput) -> Result<WorkItemInput, ToolError> {
    if let Some(title) = &fields.title {
        input.title = title.clone();
    }
    if let Some(description) = &fields.description {
        input.description = description.clone();
    }
    if let Some(state) = &fields.state {
        input.state = WorkItemState::from_slug(state).ok_or_else(|| ToolError::Refused(one_of::<WorkItemState>("state")))?;
    }
    if let Some(priority) = &fields.priority {
        input.priority = Priority::from_slug(priority)
            .ok_or_else(|| ToolError::Refused(one_of::<Priority>("priority")))?;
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
    let item = actions::work_items::create(&ctx.actor, args.board_id, space, input).await?;
    Ok(item_json(ctx, &item))
}

/// A partial change, by usernames and slugs, made whole and saved by the
/// app's action.
async fn update_work_item(ctx: &Ctx<'_>, args: WorkItemFields) -> ToolResult {
    let Some(number) = args.number else {
        return refused("which work item? Give its number");
    };
    ctx.within(args.board_id, Holder::WorkItem(number), Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let Some(item) = db::work_items::find(db, args.board_id, number).await? else {
        return refused(format!("no work item #{number} on this board"));
    };
    if item.trashed_at.is_some() {
        return refused("that work item is in the trash; a member can restore it first");
    }
    let state_before = item.state;
    let input = apply(ctx, args.board_id, &args, WorkItemInput::from_item(&item)).await?;
    let item = actions::work_items::update(&ctx.actor, args.board_id, number, input).await?;
    // A new state puts it on top of its new column, as dragging it there
    // would. (`update` has already; this only renumbers the column, which
    // changes nothing the item says.)
    if item.state != state_before {
        db::work_items::set_state(db, args.board_id, number, item.state).await?;
    }
    Ok(item_json(ctx, &item))
}

async fn trash_work_item(ctx: &Ctx<'_>, args: ItemArgs) -> ToolResult {
    actions::work_items::trash(&ctx.actor, args.board_id, args.number).await?;
    Ok(json!({ "trashed": args.number }))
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
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Study).await?;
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
    ctx.within(args.board_id, Holder::Deck(args.deck_id), Need::Read).await?;
    let Some(deck) = db::study::deck(&ctx.state.db, args.board_id, args.deck_id, ctx.user()).await? else {
        return refused("no such deck on this board");
    };
    Ok(json!({
        "id": deck.id,
        "space_id": deck.space_id,
        "title": deck.title,
        "description": deck.description,
        "in_trash": deck.trashed_at.is_some(),
        "cards": deck.cards.iter().map(|card| json!({
            "id": card.id,
            "front": card.front,
            "back": card.back,
            "front_has_drawing": card.front_diagram.is_some(),
            "back_has_drawing": card.back_diagram.is_some(),
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/decks/{}", deck.board_id, deck.id)),
    }))
}

#[derive(Deserialize)]
struct CardInput {
    front: String,
    back: String,
}

/// The cards as the app's `CardInput`, for `actions::study::checked_cards`.
fn study_cards(cards: &[CardInput]) -> Vec<StudyCard> {
    cards.iter().map(|card| StudyCard::text(card.front.as_str(), card.back.as_str())).collect()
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
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Study]).await?;
    let deck = actions::study::create_deck(&ctx.actor, args.board_id, args.space_id, &args.title, &args.description, &study_cards(&args.cards)).await?;
    get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: deck }).await
}

#[derive(Deserialize)]
struct AddCards {
    board_id: Uuid,
    deck_id: Uuid,
    cards: Vec<CardInput>,
}

async fn add_cards(ctx: &Ctx<'_>, args: AddCards) -> ToolResult {
    ctx.within(args.board_id, Holder::Deck(args.deck_id), Need::Write(Permission::Edit)).await?;
    let cards = actions::study::checked_cards(&study_cards(&args.cards))?;
    if cards.is_empty() {
        return refused("give at least one card");
    }
    let added = actions::study::add_cards(&ctx.actor, args.board_id, args.deck_id, &cards).await?;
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
    ctx.within(args.board_id, Holder::Card(args.card_id), Need::Write(Permission::Edit)).await?;
    let (front, back) = (args.front.trim(), args.back.trim());
    validate_card(front, back).map_err(ToolError::Refused)?;
    if !db::study::update_card_text(&ctx.state.db, args.board_id, args.card_id, front, back).await? {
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
    actions::study::delete_card(&ctx.actor, args.board_id, args.card_id).await?;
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
                    .filter(|rsvp| rsvp.answer == models::meeting::Answer::Going)
                    .filter_map(|rsvp| rsvp.user.username.clone())
                    .collect::<Vec<_>>(),
            }))
        })
        .collect();
    Ok(json!({ "meetings": occurrences }))
}

// --- Apps ---------------------------------------------------------------------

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

// --- Diagrams -----------------------------------------------------------------

const DIAGRAM_GUIDE: &str = "Adds a diagram to a diagram space: boxes and arrows, like draw.io. \
Shapes: {id, kind, x, y, w, h, text}, where id is any short name you pick (\"api\", \"db\"), kind one of rect, rounded, ellipse, diamond (decisions), \
parallelogram (input/output), cylinder (databases), note (a sticky note) or text (no outline), and x, y the top left in pixels, y going down; \
w and h are optional (each kind has a default, about 140 by 70). Optional: fill and stroke as #rrggbb (light fills read best), text_size small, medium or large, bold. \
Edges (arrows): {from, to, label}, where from and to are shape ids, or {x, y} for a loose end. Optional: arrow none, end (the default) or both; \
routing elbow (right angles, the default) or straight; dashed; stroke. \
Lay things out on a grid with room between them (60 to 100 pixels), flowing left to right or top to bottom; the editor snaps to 10.";

#[derive(Deserialize)]
struct ListDiagrams {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_diagrams(ctx: &Ctx<'_>, args: ListDiagrams) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Diagram).await?;
    let mut diagrams = Vec::new();
    for space in spaces {
        for diagram in db::diagrams::list(db, args.board_id, space).await? {
            diagrams.push(json!({
                "id": diagram.id,
                "space_id": diagram.space_id,
                "title": diagram.title,
                "shapes": diagram.doc.shapes.len(),
                "edges": diagram.doc.edges.len(),
                "updated_at": diagram.updated_at,
            }));
        }
    }
    Ok(json!({ "diagrams": diagrams }))
}

#[derive(Deserialize)]
struct DiagramArgs {
    board_id: Uuid,
    diagram_id: Uuid,
}

async fn get_diagram(ctx: &Ctx<'_>, args: DiagramArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Diagram(args.diagram_id), Need::Read).await?;
    let Some(diagram) = db::diagrams::find(&ctx.state.db, args.board_id, args.diagram_id).await? else {
        return refused("no such diagram on this board");
    };
    let end = |end: &End| match end.shape {
        Some(id) => json!(id),
        None => json!({ "x": end.x, "y": end.y }),
    };
    Ok(json!({
        "id": diagram.id,
        "space_id": diagram.space_id,
        "title": diagram.title,
        "version": diagram.version,
        "in_trash": diagram.trashed_at.is_some(),
        "shapes": diagram.doc.shapes,
        "edges": diagram.doc.edges.iter().map(|edge| json!({
            "id": edge.id,
            "from": end(&edge.from),
            "to": end(&edge.to),
            "label": edge.label,
            "arrow": edge.arrow,
            "routing": edge.routing,
            "dashed": edge.dashed,
            "stroke": edge.stroke,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}/diagrams/{}", args.board_id, diagram.id)),
    }))
}

/// A shape as an assistant writes it: any id, size optional.
#[derive(Deserialize)]
struct ShapeIn {
    id: String,
    kind: ShapeKind,
    x: f64,
    y: f64,
    w: Option<f64>,
    h: Option<f64>,
    #[serde(default)]
    text: String,
    fill: Option<String>,
    stroke: Option<String>,
    #[serde(default)]
    text_size: TextSize,
    #[serde(default)]
    bold: bool,
}

/// An arrow's end as an assistant writes it: a shape's id, or a point.
#[derive(Deserialize)]
#[serde(untagged)]
enum EndIn {
    Shape(String),
    Point { x: f64, y: f64 },
}

#[derive(Deserialize)]
struct EdgeIn {
    id: Option<String>,
    from: EndIn,
    to: EndIn,
    #[serde(default)]
    label: String,
    stroke: Option<String>,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    arrow: Arrow,
    #[serde(default)]
    routing: Routing,
}

/// The drawing an assistant sent, with its ids made into real ones (kept
/// where they already are, as from get_diagram), and checked.
fn diagram_doc(shapes: Vec<ShapeIn>, edges: Vec<EdgeIn>) -> Result<DiagramDoc, ToolError> {
    let mut ids: HashMap<String, Uuid> = HashMap::new();
    let mut real = |id: &str| *ids.entry(id.to_owned()).or_insert_with(|| Uuid::parse_str(id).unwrap_or_else(|_| Uuid::new_v4()));
    let mut doc = DiagramDoc::default();
    let mut seen = HashSet::new();
    for shape in shapes {
        if !seen.insert(shape.id.clone()) {
            return refused(format!("two shapes have the id {:?}", shape.id));
        }
        let (dw, dh) = shape.kind.default_size();
        doc.shapes.push(Shape {
            id: real(&shape.id),
            kind: shape.kind,
            x: shape.x,
            y: shape.y,
            w: shape.w.unwrap_or(dw),
            h: shape.h.unwrap_or(dh),
            text: shape.text,
            fill: shape.fill.filter(|fill| !fill.is_empty()),
            stroke: shape.stroke.filter(|stroke| !stroke.is_empty()),
            text_size: shape.text_size,
            bold: shape.bold,
        });
    }
    for (i, edge) in edges.into_iter().enumerate() {
        let mut end = |end: EndIn| -> Result<End, ToolError> {
            match end {
                EndIn::Point { x, y } => Ok(End::at(x, y)),
                EndIn::Shape(id) if seen.contains(&id) => {
                    let shape = doc.shape(real(&id)).expect("added above");
                    Ok(End::on(shape))
                }
                EndIn::Shape(id) => refused(format!("edge {}: there's no shape with the id {id:?}", i + 1)),
            }
        };
        let (from, to) = (end(edge.from)?, end(edge.to)?);
        doc.edges.push(Edge {
            id: edge.id.as_deref().map_or_else(Uuid::new_v4, &mut real),
            from,
            to,
            label: edge.label,
            stroke: edge.stroke.filter(|stroke| !stroke.is_empty()),
            dashed: edge.dashed,
            arrow: edge.arrow,
            routing: edge.routing,
        });
    }
    doc.validate().map_err(ToolError::Refused)?;
    Ok(doc)
}

#[derive(Deserialize)]
struct CreateDiagram {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    #[serde(default)]
    shapes: Vec<ShapeIn>,
    #[serde(default)]
    edges: Vec<EdgeIn>,
}

async fn create_diagram(ctx: &Ctx<'_>, args: CreateDiagram) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Diagram]).await?;
    // The title's checked before the drawing, as ever (the action checks it again).
    validate_diagram_title(args.title.trim()).map_err(ToolError::Refused)?;
    let doc = diagram_doc(args.shapes, args.edges)?;
    let id = actions::diagrams::create(&ctx.actor, args.board_id, args.space_id, &args.title, &doc).await?;
    get_diagram(ctx, DiagramArgs { board_id: args.board_id, diagram_id: id }).await
}

#[derive(Deserialize)]
struct UpdateDiagram {
    board_id: Uuid,
    diagram_id: Uuid,
    version: Option<i32>,
    title: Option<String>,
    shapes: Vec<ShapeIn>,
    edges: Vec<EdgeIn>,
}

async fn update_diagram(ctx: &Ctx<'_>, args: UpdateDiagram) -> ToolResult {
    ctx.within(args.board_id, Holder::Diagram(args.diagram_id), Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let doc = diagram_doc(args.shapes, args.edges)?;
    let title = args.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    if let Some(title) = title {
        validate_diagram_title(title).map_err(ToolError::Refused)?;
    }
    let base = match args.version {
        Some(version) => version,
        None => match db::diagrams::version(db, args.board_id, args.diagram_id).await? {
            Some(version) => version,
            None => return refused("no such diagram on this board"),
        },
    };
    if let Saved::Behind { latest } = actions::diagrams::save(&ctx.actor, args.board_id, args.diagram_id, base, &doc).await? {
        return refused(format!(
            "someone saved this diagram since version {base} (it's at version {} now); read it again with get_diagram and redo your change on that",
            latest.version
        ));
    }
    if let Some(title) = title {
        actions::diagrams::rename(&ctx.actor, args.board_id, args.diagram_id, title).await?;
    }
    get_diagram(ctx, DiagramArgs { board_id: args.board_id, diagram_id: args.diagram_id }).await
}

// --- Slide spaces ---------------------------------------------------------------

const PRESENTATION_GUIDE: &str = "Adds a presentation to a slide space: slides, each a layout filled in with Markdown, which the board can present and follow along. \
Slides: {layout, title, body, aside, notes}. layout is title (a big title, with a subtitle in body), content (the default: title over Markdown in body: \
lists, code, equations, pictures as ![](https://...)), columns (title over two columns: body on the left, aside on the right), section (a big heading \
between parts, optional subtitle in body) or picture (body is the picture, title its caption). notes are the speaker's notes, shown only in the presenter view. \
Keep a slide to a heading and three to six short points; split more over several slides, and start with a title slide. \
theme is paper (the default: dark on white), night, sand, ocean or mint.";

#[derive(Deserialize)]
struct SlideIn {
    id: Option<Uuid>,
    #[serde(default)]
    layout: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    aside: String,
    #[serde(default)]
    notes: String,
}

/// The slides an assistant sent, as a presentation: layouts and the theme
/// read from their slugs, ids kept where given (and not repeated) and made
/// where not.
fn slide_doc(theme: Option<String>, slides: Vec<SlideIn>) -> Result<SlideDoc, ToolError> {
    let theme = match theme.as_deref() {
        None | Some("") => SlideTheme::default(),
        Some(slug) => match SlideTheme::from_slug(slug) {
            Some(theme) => theme,
            None => return refused(one_of::<SlideTheme>("theme")),
        },
    };
    let mut seen = HashSet::new();
    let mut doc = SlideDoc { theme, slides: Vec::with_capacity(slides.len()) };
    for (i, slide) in slides.into_iter().enumerate() {
        let layout = match slide.layout.as_deref() {
            None | Some("") => SlideLayout::default(),
            Some(slug) => match SlideLayout::from_slug(slug) {
                Some(layout) => layout,
                None => return refused(format!("slide {}: {}", i + 1, one_of::<SlideLayout>("layout"))),
            },
        };
        let id = slide.id.filter(|id| seen.insert(*id)).unwrap_or_else(Uuid::new_v4);
        seen.insert(id);
        doc.slides.push(Slide { id, layout, title: slide.title.trim().to_owned(), body: slide.body, aside: slide.aside, notes: slide.notes });
    }
    doc.validate().map_err(ToolError::Refused)?;
    Ok(doc)
}

#[derive(Deserialize)]
struct ListPresentations {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_presentations(ctx: &Ctx<'_>, args: ListPresentations) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Slides).await?;
    let mut presentations = Vec::new();
    for space in spaces {
        for presentation in db::presentations::list(db, args.board_id, space).await? {
            presentations.push(json!({
                "id": presentation.id,
                "space_id": presentation.space_id,
                "title": presentation.title,
                "theme": presentation.theme.slug(),
                "slides": presentation.slide_count,
                "updated_at": presentation.updated_at,
            }));
        }
    }
    Ok(json!({ "presentations": presentations }))
}

#[derive(Deserialize)]
struct PresentationArgs {
    board_id: Uuid,
    presentation_id: Uuid,
}

async fn get_presentation(ctx: &Ctx<'_>, args: PresentationArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Presentation(args.presentation_id), Need::Read).await?;
    let Some(presentation) = db::presentations::find(&ctx.state.db, args.board_id, args.presentation_id).await? else {
        return refused("no such presentation on this board");
    };
    let slides: Vec<Value> = presentation
        .doc
        .slides
        .iter()
        .map(|slide| {
            json!({
                "id": slide.id,
                "layout": slide.layout.slug(),
                "title": slide.title,
                "body": slide.body,
                "aside": slide.aside,
                "notes": slide.notes,
            })
        })
        .collect();
    Ok(json!({
        "id": presentation.id,
        "space_id": presentation.space_id,
        "title": presentation.title,
        "theme": presentation.doc.theme.slug(),
        "version": presentation.version,
        "in_trash": presentation.trashed_at.is_some(),
        "slides": slides,
    }))
}

#[derive(Deserialize)]
struct CreatePresentation {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    theme: Option<String>,
    slides: Vec<SlideIn>,
}

async fn create_presentation(ctx: &Ctx<'_>, args: CreatePresentation) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Slides]).await?;
    validate_presentation_title(args.title.trim()).map_err(ToolError::Refused)?;
    let doc = slide_doc(args.theme, args.slides)?;
    let id = actions::slides::create(&ctx.actor, args.board_id, args.space_id, &args.title, &doc).await?;
    get_presentation(ctx, PresentationArgs { board_id: args.board_id, presentation_id: id }).await
}

#[derive(Deserialize)]
struct UpdatePresentation {
    board_id: Uuid,
    presentation_id: Uuid,
    version: Option<i32>,
    title: Option<String>,
    theme: Option<String>,
    slides: Vec<SlideIn>,
}

async fn update_presentation(ctx: &Ctx<'_>, args: UpdatePresentation) -> ToolResult {
    ctx.within(args.board_id, Holder::Presentation(args.presentation_id), Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let title = args.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    if let Some(title) = title {
        validate_presentation_title(title).map_err(ToolError::Refused)?;
    }
    let Some(current) = db::presentations::find(db, args.board_id, args.presentation_id).await? else {
        return refused("no such presentation on this board");
    };
    // Left out, the theme stays as it is.
    let theme = args.theme.or_else(|| Some(current.doc.theme.slug().to_owned()));
    let doc = slide_doc(theme, args.slides)?;
    let base = args.version.unwrap_or(current.version);
    if let SlidesSaved::Behind { latest } = actions::slides::save(&ctx.actor, args.board_id, args.presentation_id, base, &doc).await? {
        return refused(format!(
            "someone saved this presentation since version {base} (it's at version {} now); read it again with get_presentation and redo your change on that",
            latest.version
        ));
    }
    if let Some(title) = title {
        actions::slides::rename(&ctx.actor, args.board_id, args.presentation_id, title).await?;
    }
    get_presentation(ctx, PresentationArgs { board_id: args.board_id, presentation_id: args.presentation_id }).await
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
    enum_schema::<WorkItemState>()
}

/// A string that's one of `T`'s slugs, in declaration order.
fn enum_schema<T: Slugged>() -> Value {
    slugs_schema(T::ALL)
}

/// A string that's one of `values`' slugs, in the order given: for a schema
/// that lists them other than as declared.
fn slugs_schema<T: Slugged>(values: &[T]) -> Value {
    json!({ "type": "string", "enum": values.iter().map(|value| value.slug()).collect::<Vec<_>>() })
}

/// "`field` is one of a, b, c", for a slug the enum doesn't know.
fn one_of<T: Slugged>(field: &str) -> String {
    let slugs: Vec<&str> = T::ALL.iter().map(|value| value.slug()).collect();
    format!("{field} is one of {}", slugs.join(", "))
}

fn cards_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_BULK,
        "items": object(
            json!({
                "front": { "type": "string", "maxLength": MAX_FRONT, "description": "Markdown." },
                "back": { "type": "string", "maxLength": MAX_BACK, "description": "Markdown." },
            }),
            &["front", "back"],
        ),
    })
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
        assert_eq!(all.len(), all_tools().count());
        assert!(read.len() < all.len());
        assert!(read.iter().all(|tool| tool["annotations"]["readOnlyHint"] == true));
    }

    #[test]
    fn every_tool_has_a_unique_name_and_an_object_schema() {
        let mut names: Vec<&str> = all_tools().map(|tool| tool.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all_tools().count());
        for tool in all_tools() {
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

fn slides_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_SLIDES,
        "items": object(
            json!({
                "id": uuid("Keep a slide's id from get_presentation to keep it the same slide; leave out for a new one."),
                "layout": enum_schema::<SlideLayout>(),
                "title": { "type": "string", "maxLength": MAX_SLIDE_TITLE, "description": "Plain text: the heading, or a picture's caption." },
                "body": { "type": "string", "maxLength": MAX_SLIDE_TEXT, "description": "Markdown: the subtitle, the content, the left column or the picture." },
                "aside": { "type": "string", "maxLength": MAX_SLIDE_TEXT, "description": "Markdown: the right column (columns layout only)." },
                "notes": { "type": "string", "maxLength": MAX_SLIDE_TEXT, "description": "The speaker's notes, Markdown." },
            }),
            &[],
        ),
    })
}

fn shapes_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_SHAPES,
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Any name, unique in the diagram, that edges use to point at it." },
                "kind": enum_schema::<ShapeKind>(),
                "x": { "type": "number" },
                "y": { "type": "number" },
                "w": { "type": "number", "minimum": 4 },
                "h": { "type": "number", "minimum": 4 },
                "text": { "type": "string" },
                "fill": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
                "stroke": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
                "text_size": enum_schema::<TextSize>(),
                "bold": { "type": "boolean" },
            },
            "required": ["id", "kind", "x", "y"],
        },
    })
}

fn edges_schema() -> Value {
    let end = json!({
        "oneOf": [
            { "type": "string", "description": "A shape's id." },
            { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"] },
        ],
    });
    json!({
        "type": "array",
        "maxItems": MAX_EDGES,
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "from": end.clone(),
                "to": end,
                "label": { "type": "string" },
                "arrow": enum_schema::<Arrow>(),
                // Elbow, the default, first.
                "routing": slugs_schema(&[Routing::Elbow, Routing::Straight]),
                "dashed": { "type": "boolean" },
                "stroke": { "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" },
            },
            "required": ["from", "to"],
        },
    })
}

#[cfg(test)]
mod diagram_tests {
    use super::*;

    fn input(value: Value) -> (Vec<ShapeIn>, Vec<EdgeIn>) {
        (serde_json::from_value(value["shapes"].clone()).unwrap(), serde_json::from_value(value["edges"].clone()).unwrap())
    }

    #[test]
    fn assistants_name_shapes_their_own_way() {
        let (shapes, edges) = input(json!({
            "shapes": [
                { "id": "api", "kind": "rounded", "x": 0, "y": 0, "text": "API" },
                { "id": "db", "kind": "cylinder", "x": 240, "y": 0, "w": 90, "h": 100, "fill": "#dbe9fb" },
            ],
            "edges": [
                { "from": "api", "to": "db", "label": "reads" },
                { "from": "db", "to": { "x": 500, "y": 50 }, "arrow": "both", "routing": "straight" },
            ],
        }));
        let doc = diagram_doc(shapes, edges).unwrap();
        let (api, db) = (&doc.shapes[0], &doc.shapes[1]);
        assert_eq!((api.w, api.h), ShapeKind::Rounded.default_size());
        assert_eq!(doc.edges[0].from.shape, Some(api.id));
        assert_eq!(doc.edges[0].to.shape, Some(db.id));
        assert_eq!((doc.edges[1].to.shape, doc.edges[1].to.x), (None, 500.0));
        assert_eq!((doc.edges[1].arrow, doc.edges[1].routing), (Arrow::Both, Routing::Straight));

        // Real ids, as get_diagram gives them, are kept.
        let id = Uuid::new_v4();
        let (shapes, edges) = input(json!({ "shapes": [{ "id": id.to_string(), "kind": "rect", "x": 0, "y": 0 }], "edges": [] }));
        assert_eq!(diagram_doc(shapes, edges).unwrap().shapes[0].id, id);
    }

    #[test]
    fn bad_drawings_are_refused() {
        let (shapes, edges) = input(json!({ "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0 }], "edges": [{ "from": "a", "to": "nope" }] }));
        assert!(matches!(diagram_doc(shapes, edges), Err(ToolError::Refused(message)) if message.contains("nope")));
        let (shapes, edges) = input(json!({
            "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0 }, { "id": "a", "kind": "rect", "x": 9, "y": 9 }],
            "edges": [],
        }));
        assert!(diagram_doc(shapes, edges).is_err());
        let (shapes, edges) = input(json!({ "shapes": [{ "id": "a", "kind": "rect", "x": 0, "y": 0, "fill": "red" }], "edges": [] }));
        assert!(diagram_doc(shapes, edges).is_err());
    }
}
