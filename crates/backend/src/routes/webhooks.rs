//! Webhooks' addresses (`actions::webhooks::post`): `POST
//! /api/webhooks/<id>/<secret>` takes a body in Discord's shape, and
//! `…/slack` one in Slack's (`crate::webhooks`). Each answers as its
//! original does: Discord's 204, or with `?wait=true` the message; Slack's
//! `ok`. A thread key can come in the body or as `?thread_key=`, for
//! senders whose body is fixed.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    actions::{self, ActionError},
    state::AppState,
    webhooks::{Discord, Incoming, Slack},
};

/// The largest body taken: far more than a message holds, for senders
/// that pad theirs out (Slack's blocks, Discord's embeds).
const MAX_BODY_BYTES: usize = 64 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/webhooks/{id}/{secret}", post(discord))
        .route("/api/webhooks/{id}/{secret}/slack", post(slack))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Options {
    /// Discord's: answer with the message, not 204.
    wait: bool,
    thread_key: Option<String>,
}

/// The address's two parts. The id as text, so a malformed one is "no
/// such webhook", not axum's own complaint.
type Address = Path<(String, String)>;

async fn discord(
    State(state): State<AppState>,
    Path((id, secret)): Address,
    Query(options): Query<Options>,
    body: Bytes,
) -> Response {
    let incoming = match serde_json::from_slice::<Discord>(&body) {
        Ok(payload) => payload.into_message(),
        Err(_) => return discord_error(StatusCode::BAD_REQUEST, "the body isn't a JSON object in Discord's shape"),
    };
    match send(&state, &id, &secret, incoming, options.thread_key).await {
        Ok(message) if options.wait => Json(json!({
            "id": message.id,
            "channel_id": message.channel_id,
            "content": message.body,
            "timestamp": message.created_at,
        }))
        .into_response(),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err((status, message)) => discord_error(status, &message),
    }
}

async fn slack(
    State(state): State<AppState>,
    Path((id, secret)): Address,
    Query(options): Query<Options>,
    body: Bytes,
) -> Response {
    let incoming = match serde_json::from_slice::<Slack>(&body) {
        Ok(payload) => payload.into_message(),
        Err(_) => return (StatusCode::BAD_REQUEST, "invalid_payload").into_response(),
    };
    match send(&state, &id, &secret, incoming, options.thread_key).await {
        Ok(_) => "ok".into_response(),
        Err((status, message)) => (status, message).into_response(),
    }
}

/// Posts `incoming`, with the query's thread key if the body had none.
async fn send(
    state: &AppState,
    id: &str,
    secret: &str,
    mut incoming: Incoming,
    thread_key: Option<String>,
) -> Result<models::channel::ChannelMessage, (StatusCode, String)> {
    let Ok(id) = id.parse::<Uuid>() else {
        return Err((StatusCode::NOT_FOUND, "no such webhook".to_owned()));
    };
    incoming.thread_key = incoming.thread_key.or(thread_key);
    actions::webhooks::post(state, id, secret, incoming).await.map_err(|err| {
        let status = match &err {
            ActionError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ActionError::NotFound(_) => StatusCode::NOT_FOUND,
            ActionError::Forbidden(_) => StatusCode::FORBIDDEN,
            ActionError::TooMany(_) => StatusCode::TOO_MANY_REQUESTS,
            ActionError::Internal(err) => {
                tracing::error!("posting through a webhook: {err}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        (status, err.message().into_owned())
    })
}

/// An error as Discord words one.
fn discord_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message, "code": 0 }))).into_response()
}
