//! Personal access tokens for MCP clients (`models::token`,
//! docs/guides/mcp.md): made, listed and revoked by their owner.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::token::{ApiToken, CreatedToken, NewToken};

#[cfg(feature = "server")]
use crate::{
    models::token::{SHOWN_PREFIX, TOKEN_PREFIX},
    server::{
        auth::session::{CurrentUser, hash_token, new_token},
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// How many live tokens one person can have.
pub const MAX_TOKENS: i64 = 20;

/// Your tokens, newest first (never the tokens themselves).
#[get("/api/account/tokens", user: CurrentUser, state: Extension<AppState>)]
pub async fn my_tokens() -> Result<Vec<ApiToken>, HttpError> {
    db::api_tokens::list(&state.db, user.0.id).await.or_internal()
}

/// Makes a token, and returns it with its secret: the only time that's
/// shown. The boards it names must be yours.
#[post("/api/account/tokens", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_token(input: NewToken) -> Result<CreatedToken, HttpError> {
    let db = &state.db;
    let mut input = input;
    input.name = input.name.trim().to_owned();
    if let Some(boards) = &mut input.boards {
        boards.sort();
        boards.dedup();
    }
    input.validate().map_err(bad_request)?;
    for &board in input.boards.iter().flatten() {
        let member = db::boards::member_access(db, board, user.0.id).await.or_internal()?;
        member.is_some().or_forbidden("you can only name boards you're on")?;
    }
    if db::api_tokens::count(db, user.0.id).await.or_internal()? >= MAX_TOKENS {
        return Err(bad_request(format!("you can have at most {MAX_TOKENS} tokens; revoke one you don't use")));
    }
    let (random, _) = new_token();
    let secret = format!("{TOKEN_PREFIX}{random}");
    let prefix: String = secret.chars().take(SHOWN_PREFIX).collect();
    let id = db::api_tokens::create(db, user.0.id, &input, &hash_token(&secret), &prefix).await.or_internal()?;
    let tokens = db::api_tokens::list(db, user.0.id).await.or_internal()?;
    let token = tokens.into_iter().find(|token| token.id == id).or_internal_server_error("internal error")?;
    Ok(CreatedToken { token, secret })
}

/// Revokes one of your tokens: it stops working at once.
#[post("/api/account/tokens/{id}/revoke", user: CurrentUser, state: Extension<AppState>)]
pub async fn revoke_token(id: Uuid) -> Result<(), HttpError> {
    let revoked = db::api_tokens::revoke(&state.db, user.0.id, id).await.or_internal()?;
    revoked.or_not_found("no such token, or it's revoked already")
}

/// Where MCP clients connect: the site's address and `/mcp`.
#[get("/api/mcp-url", state: Extension<AppState>)]
pub async fn mcp_url() -> Result<String, HttpError> {
    Ok(format!("{}/mcp", state.public_url.trim_end_matches('/')))
}
