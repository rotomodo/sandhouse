//! What MCP clients can do: one `Tool` per action, each with its JSON
//! Schema (what `tools/list` shows) and its handler. A handler that changes
//! something calls the same `backend::actions` function the app's server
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
//!
//! This file is what every tool shares: `Tool`, the catalog and dispatch,
//! `Ctx`, refusals, the schema helpers and lookups more than one area uses.
//! The tools themselves are in `tools/`, a file per area, each with its own
//! `TOOLS`, joined by `GROUPS`.

use futures_util::future::BoxFuture;
use schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{INTERNAL_ERROR, INVALID_PARAMS, RpcError};
use crate::{
    actions::{ActionError, Actor, Need},
    db::{
        self,
        api_tokens::Bearer,
        spaces::{Holder, Sight},
    },
    state::AppState,
};
use models::{
    board::Access,
    slug::Slugged,
    space::{Space, SpaceKind},
    token::TokenAccess,
    user::PublicUser,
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

// The tools, a file per area.
mod apps;
mod files;
mod images;
mod latex;
mod meetings;
mod spaces;
mod subitems;
mod work_items;

/// Every tool, area by area, in the order `tools/list` gives them.
const GROUPS: &[&[Tool]] = &[
    spaces::TOOLS,
    files::TOOLS,
    work_items::TOOLS,
    subitems::TOOLS,
    meetings::TOOLS,
    apps::TOOLS,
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
    effect: Effect,
    schema: fn() -> Value,
}

/// What a tool does to the board.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// Only reads.
    Read,
    /// Changes something (left out for read-only tokens).
    Write,
    /// Changes something in a way that's hard to take back: it trashes or
    /// deletes.
    Destructive,
}

impl Effect {
    /// Whether it changes anything.
    fn writes(self) -> bool {
        self != Effect::Read
    }
}

/// The tools a token can use: all, or for a read-only one, those that only
/// read.
pub(super) fn catalog(bearer: &Bearer) -> Vec<Value> {
    all_tools()
        .filter(|tool| !tool.effect.writes() || bearer.access == TokenAccess::Write)
        .map(|tool| {
            json!({
                "name": tool.name,
                "title": tool.title,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "title": tool.title,
                    "readOnlyHint": !tool.effect.writes(),
                    "destructiveHint": tool.effect == Effect::Destructive,
                    "idempotentHint": !tool.effect.writes(),
                    "openWorldHint": false,
                },
            })
        })
        .collect()
}

/// Runs `tools/call`.
pub(super) async fn call(state: &AppState, bearer: &Bearer, params: &Value) -> Result<Value, RpcError> {
    let name =
        params.get("name").and_then(Value::as_str).ok_or_else(|| RpcError::new(INVALID_PARAMS, "which tool?"))?;
    let tool = all_tools()
        .find(|tool| tool.name == name)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("no tool {name}")))?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(args) => args.clone(),
    };
    let ctx = Ctx { state, bearer, actor: Actor::mcp(state, bearer) };
    let result = if tool.effect.writes() && bearer.access != TokenAccess::Write {
        refused("this token is read only; make one that can write on your SandHouse account page")
    } else {
        (tool.run)(&ctx, &args).await
    };
    match result {
        Ok(data) => {
            if tool.effect.writes() {
                let token = bearer.token_id.map_or_else(|| "browser session (WebMCP)".to_owned(), |id| id.to_string());
                tracing::info!(tool = name, user = %bearer.user_id, %token, "MCP change");
            }
            let text = serde_json::to_string_pretty(&data).unwrap_or_default();
            let mut result = json!({ "content": [{ "type": "text", "text": text }], "isError": false });
            if data.is_object() {
                result["structuredContent"] = data;
            }
            Ok(result)
        }
        Err(ToolError::Refused(message)) => {
            Ok(json!({ "content": [{ "type": "text", "text": message }], "isError": true }))
        }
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

// --- Shared by the areas ---------------------------------------------------

#[derive(Deserialize)]
struct BoardArgs {
    board_id: Uuid,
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
        None => db::spaces::list(&ctx.state.db, board, ctx.user())
            .await?
            .into_iter()
            .filter(|s| s.kind == kind)
            .map(|s| s.id)
            .collect(),
    })
}

/// The members of `board` with these usernames, in the order given (case
/// and a leading `@` don't matter); refused, naming it, if one isn't.
async fn members_named(ctx: &Ctx<'_>, board: Uuid, usernames: &[impl AsRef<str>]) -> Result<Vec<Uuid>, ToolError> {
    let members =
        db::boards::settings(&ctx.state.db, board).await?.map(|settings| settings.members).unwrap_or_default();
    usernames
        .iter()
        .map(|username| {
            let username = username.as_ref().trim().trim_start_matches('@');
            members
                .iter()
                .find(|member| member.user.username.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(username)))
                .map(|member| member.user.id)
                .ok_or_else(|| ToolError::Refused(format!("nobody called {username} is on this board")))
        })
        .collect()
}

/// Who did something (trashed it, edited it), by username.
fn by(user: &Option<PublicUser>) -> Option<String> {
    user.as_ref().and_then(|user| user.username.clone())
}

// --- Schemas ------------------------------------------------------------------

/// The input schema of a tool whose arguments are `T`, made from its type
/// (`#[derive(JsonSchema)]`, each field's doc comment its description): an
/// object, every subschema inline (no `$ref`s, which some clients don't
/// follow), its `required` fields listed even when there are none, and no
/// other properties. The way new tools' schemas are written; the rest are
/// still `object(...)`.
fn schema_of<T: JsonSchema>() -> Value {
    let generator = SchemaSettings::draft2020_12()
        .with(|settings| {
            settings.inline_subschemas = true;
            settings.meta_schema = None;
        })
        .into_generator();
    let mut schema = generator.into_root_schema_for::<T>().to_value();
    if let Some(root) = schema.as_object_mut() {
        // The type's name, which says nothing to an assistant.
        root.remove("title");
        root.entry("required").or_insert_with(|| json!([]));
        root.insert("additionalProperties".into(), Value::Bool(false));
    }
    schema
}

/// For `#[schemars(schema_with = "slugs::<T>")]` on a field that takes one
/// of `T`'s slugs as a string (`enum_schema`).
fn slugs<T: Slugged>(_: &mut SchemaGenerator) -> Schema {
    Schema::try_from(enum_schema::<T>()).unwrap_or_default()
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn bearer(access: TokenAccess) -> Bearer {
        Bearer { token_id: None, user_id: Uuid::nil(), access, boards: None, verified: true }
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
    fn schemas_made_from_types_are_plain_objects() {
        #[derive(Deserialize, JsonSchema)]
        #[allow(dead_code)]
        struct Args {
            /// The board's id, from list_boards.
            board_id: Uuid,
            #[schemars(schema_with = "slugs::<SpaceKind>")]
            kind: String,
            note: Option<String>,
        }
        let schema = schema_of::<Args>();
        assert_eq!(schema["type"], "object");
        let mut required: Vec<&str> =
            schema["required"].as_array().unwrap().iter().map(|field| field.as_str().unwrap()).collect();
        required.sort();
        assert_eq!(required, ["board_id", "kind"]);
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["board_id"]["format"], "uuid");
        assert_eq!(schema["properties"]["board_id"]["description"], "The board's id, from list_boards.");
        assert_eq!(schema["properties"]["kind"]["enum"], enum_schema::<SpaceKind>()["enum"]);
        assert!(schema.get("$schema").is_none() && schema.get("title").is_none());
        assert!(!schema.to_string().contains("$ref"));
    }

    #[test]
    fn bad_arguments_say_what_is_wrong() {
        let err = parse::<BoardArgs>(&json!({ "board_id": "nope" })).err().unwrap();
        assert!(matches!(err, ToolError::Refused(message) if message.starts_with("bad arguments")));
    }
}
