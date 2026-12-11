//! Unsubscribing from the emails about unopened notices (`inbox_emails`).
//! A plain route, posted to two ways: by the `/unsubscribe` page's button
//! (a form with the token in it, so it works before the wasm loads), and
//! by mail apps' own unsubscribe button, which posts
//! `List-Unsubscribe=One-Click` to the address in the email's
//! `List-Unsubscribe` header, the token in its query (RFC 8058). The token
//! is all it takes: no sign-in, as the email's reader may not be.

use axum::{
    Form, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
    routing::post,
};
use serde::Deserialize;
use sqlx::types::Uuid;

use crate::{db, error::ApiError, state::AppState};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/email/unsubscribe", post(unsubscribe))
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<Uuid>,
}

#[derive(Deserialize)]
struct UnsubscribeForm {
    token: Option<Uuid>,
    /// Sent by mail apps' one-click button, never by the page.
    #[serde(rename = "List-Unsubscribe")]
    one_click: Option<String>,
}

async fn unsubscribe(
    State(state): State<AppState>,
    Query(query): Query<TokenQuery>,
    Form(form): Form<UnsubscribeForm>,
) -> Result<Response, ApiError> {
    let found = match form.token.or(query.token) {
        Some(token) => db::inbox_emails::unsubscribe(&state.db, token).await?,
        None => false,
    };
    // A mail app wants a status, not a page.
    if form.one_click.is_some() {
        let status = if found { StatusCode::OK } else { StatusCode::NOT_FOUND };
        return Ok(status.into_response());
    }
    let to = if found { "/unsubscribe?done=true" } else { "/unsubscribe?error=true" };
    Ok(Redirect::to(to).into_response())
}
