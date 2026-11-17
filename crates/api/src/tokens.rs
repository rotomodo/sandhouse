//! Personal access tokens for MCP clients (`models::token`,
//! docs/guides/mcp.md): made, listed and revoked by their owner.

use dioxus::prelude::*;
use uuid::Uuid;

use models::token::{ApiToken, CreatedToken, NewToken};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    auth::session::{CurrentUser, hash_token, new_token},
    db::{self, api_tokens::Created},
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use models::token::{MAX_TOKENS, SHOWN_PREFIX, TOKEN_PREFIX, too_many_tokens};

/// Your tokens, newest first (never the tokens themselves).
#[get("/api/account/tokens", user: CurrentUser, state: Extension<AppState>)]
pub async fn my_tokens() -> Result<Vec<ApiToken>, HttpError> {
    db::api_tokens::list(&state.db, user.0.id).await.or_internal()
}

/// Makes a token, and returns it with its secret: the only time that's
/// shown. The boards it names must be yours.
#[post("/api/account/tokens", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_token(mut input: NewToken) -> Result<CreatedToken, HttpError> {
    input.normalize();
    input.validate().map_err(bad_request)?;
    let (random, _) = new_token();
    let secret = format!("{TOKEN_PREFIX}{random}");
    let prefix: String = secret.chars().take(SHOWN_PREFIX).collect();
    let hash = hash_token(&secret);
    match db::api_tokens::create_capped(&state.db, user.0.id, &input, &hash, &prefix, MAX_TOKENS).await.or_internal()? {
        Created::Token(token) => Ok(CreatedToken { token, secret }),
        Created::NotOnBoards => Err(HttpError::new(StatusCode::FORBIDDEN, "you can only name boards you're on")),
        Created::TooMany => Err(bad_request(too_many_tokens())),
    }
}

/// Revokes one of your tokens: it stops working at once.
#[post("/api/account/tokens/{id}/revoke", user: CurrentUser, state: Extension<AppState>)]
pub async fn revoke_token(id: Uuid) -> Result<(), HttpError> {
    db::api_tokens::revoke(&state.db, user.0.id, id).await.found_or("no such token, or it's revoked already")
}

/// Where MCP clients connect: the site's address and `/mcp`.
#[get("/api/mcp-url", state: Extension<AppState>)]
pub async fn mcp_url() -> Result<String, HttpError> {
    Ok(format!("{}/mcp", state.public_url.trim_end_matches('/')))
}
