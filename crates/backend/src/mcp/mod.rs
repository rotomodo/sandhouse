//! The MCP server: `POST /mcp`, so AI assistants and other tools can work in
//! a board for one of its members (docs/guides/mcp.md).
//!
//! It speaks the Model Context Protocol's Streamable HTTP transport in its
//! simplest form: every request is one JSON-RPC message (or a batch) and
//! gets one JSON response; there are no server-sent events, since nothing
//! here streams or calls back. `GET` and `DELETE` answer 405, which tells
//! clients exactly that.
//!
//! Every request carries a token (`Authorization: Bearer …`): a personal
//! one made on the account page (`sh_pat_…`, `db::api_tokens`), or one an
//! app got through OAuth (`sh_oat_…`, `backend::oauth`), checked the same
//! way. What a call may do is the least of:
//!
//! - the token: read only or read and write, all the user's boards or some;
//! - the board: MCP is off until its settings turn it on;
//! - the user's role there: `mcp.read` to use MCP at all, `mcp.write` to
//!   change anything, and then the permission the same change needs in the
//!   app (`Permission::Edit` for a page, and so on).
//!
//! The tools themselves are in `tools/`, a file per area, and what they
//! share in `tools.rs`; this file is the protocol. The same tools are also
//! offered to agents in the browser (WebMCP), through the website's own
//! session: `browser.rs`.

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};

use crate::{
    auth::session::hash_token,
    db::{self, api_tokens::Bearer},
    oauth,
    state::AppState,
};

mod browser;
mod tools;

/// The protocol versions we speak, newest first. We answer `initialize`
/// with the client's if it's one of these, else the newest.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// What a client is told about this server when it connects.
const INSTRUCTIONS: &str = "SandHouse boards: pages, todo boards (work items), wikis, study decks, diagrams, slides, \
LaTeX documents and meetings. \
Start with list_boards, then get_board for a board's spaces. Ids are UUIDs; work items are known by their number. \
Pages, study decks and quizzes, diagrams, slides and LaTeX documents are files: list_files shows them, read_file, \
write_file and edit_file change them, and file_history keeps their versions. \
Pages and work item descriptions are Markdown; to show a picture in one, upload it with upload_image and put the \
Markdown it returns in. Things moved to the trash come back with the restore tools (list_trash shows them). You act \
as the user who made the token, with what their role on each board allows; a board's owner or admins turn MCP on in \
its settings.";

pub fn router() -> Router<AppState> {
    // Room for a picture (`upload_image`) or a LaTeX document's file
    // (`write_file` with a `path`) as base64, which adds a third.
    let largest = models::post::POST_IMAGE_MAX_BYTES.max(models::latex::MAX_UPLOAD);
    let limit = largest * 4 / 3 + 256 * 1024;
    Router::new()
        .route("/mcp", post(handle).layer(DefaultBodyLimit::max(limit)).get(not_here).delete(not_here))
        .route(browser::PATH, post(browser::handle).layer(DefaultBodyLimit::max(limit)).get(not_here).delete(not_here))
}

/// No event stream, and no sessions to end.
async fn not_here() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, HeaderValue::from_static("POST"))]).into_response()
}

async fn handle(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // A page in a browser elsewhere mustn't be able to drive this (DNS
    // rebinding); MCP clients don't send an Origin, browsers on our own
    // site do.
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok())
        && !same_origin(origin, &state.public_url)
    {
        return (StatusCode::FORBIDDEN, "cross-origin requests aren't allowed").into_response();
    }

    let bearer = match authenticate(&state, &headers).await {
        Ok(bearer) => bearer,
        Err(response) => return *response,
    };
    respond(&state, &bearer, &body).await
}

/// Answers a request's JSON-RPC message (or batch) for `bearer`.
async fn respond(state: &AppState, bearer: &Bearer, body: &[u8]) -> Response {
    let message: Value = match serde_json::from_slice(body) {
        Ok(message) => message,
        Err(_) => return json_response(error_response(Value::Null, PARSE_ERROR, "that isn't JSON")),
    };
    let reply = match message {
        Value::Array(batch) if !batch.is_empty() => {
            let mut replies = Vec::new();
            for message in batch {
                if let Some(reply) = dispatch(state, bearer, message).await {
                    replies.push(reply);
                }
            }
            (!replies.is_empty()).then_some(Value::Array(replies))
        }
        message => dispatch(state, bearer, message).await,
    };
    match reply {
        Some(reply) => json_response(reply),
        // Only notifications (and responses) came in: nothing to say.
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// The token's user, or the 401 that tells a client to sign in. The
/// challenge points at our OAuth metadata (RFC 9728), which is how clients
/// like Claude find where to send the user (`backend::oauth`).
async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Bearer, Box<Response>> {
    let metadata = oauth::resource_metadata_url(state);
    let unauthorized = |message: &'static str, sent_one: bool| {
        // No `error` when no token came at all (RFC 6750, section 3.1).
        let error =
            if sent_one { format!(r#", error="invalid_token", error_description="{message}""#) } else { String::new() };
        let challenge =
            format!(r#"Bearer realm="SandHouse", resource_metadata="{metadata}", scope="mcp:read mcp:write"{error}"#);
        let challenge = HeaderValue::from_str(&challenge).unwrap_or(HeaderValue::from_static("Bearer"));
        Box::new((StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, challenge)], message).into_response())
    };
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer ")))
        .map(str::trim)
        .filter(|token| !token.is_empty());
    let Some(token) = token else {
        return Err(unauthorized(
            "sign in through your MCP client, or send a personal access token from your SandHouse account page as a Bearer token",
            false,
        ));
    };
    match db::api_tokens::authenticate(&state.db, &hash_token(token)).await {
        Ok(Some(bearer)) => Ok(bearer),
        Ok(None) => Err(unauthorized("that token isn't valid: it may have been revoked or have expired", true)),
        Err(err) => {
            tracing::error!("checking an MCP token: {err}");
            Err(Box::new((StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response()))
        }
    }
}

/// Answers one JSON-RPC message; `None` for notifications and anything
/// else that wants no reply.
async fn dispatch(state: &AppState, bearer: &Bearer, message: Value) -> Option<Value> {
    let Value::Object(message) = message else {
        return Some(error_response(Value::Null, INVALID_REQUEST, "expected a JSON-RPC message"));
    };
    let id = message.get("id").cloned();
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response to something we never asked, or garbage.
        return id.map(|id| error_response(id, INVALID_REQUEST, "expected a method"));
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // Notifications (no id) get no answer, whatever they say.
    let id = id?;

    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::catalog(bearer) })),
        "tools/call" => tools::call(state, bearer, &params).await,
        // Nothing to offer here, but saying so beats an error for clients
        // that ask anyway.
        "resources/list" => Ok(json!({ "resources": [] })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        _ => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(err) => error_response(id, err.code, &err.message),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "sandhouse", "title": "SandHouse", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

/// A JSON-RPC error.
#[derive(Debug)]
pub(super) struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    pub(super) fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
pub(super) const INVALID_PARAMS: i64 = -32602;
pub(super) const INTERNAL_ERROR: i64 = -32603;

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn json_response(body: Value) -> Response {
    ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], body.to_string()).into_response()
}

/// Whether `origin` (an Origin header) is the site at `public_url`.
pub(crate) fn same_origin(origin: &str, public_url: &str) -> bool {
    let site = |url: &str| url::Url::parse(url).ok().map(|url| url.origin().ascii_serialization());
    site(origin).is_some_and(|origin| Some(origin) == site(public_url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_site_counts_as_the_same_origin() {
        assert!(same_origin("https://sandhouse.app", "https://sandhouse.app/"));
        assert!(same_origin("http://localhost:8035", "http://localhost:8035"));
        assert!(!same_origin("https://evil.example", "https://sandhouse.app"));
        assert!(!same_origin("http://sandhouse.app", "https://sandhouse.app"));
        assert!(!same_origin("null", "https://sandhouse.app"));
    }

    #[test]
    fn initialize_picks_a_version_we_speak() {
        let answer = initialize(&json!({ "protocolVersion": "2025-03-26" }));
        assert_eq!(answer["protocolVersion"], "2025-03-26");
        let answer = initialize(&json!({ "protocolVersion": "1999-01-01" }));
        assert_eq!(answer["protocolVersion"], PROTOCOL_VERSIONS[0]);
        assert!(answer["capabilities"]["tools"].is_object());
    }
}
