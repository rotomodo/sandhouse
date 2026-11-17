//! Direct messages: who you're talking with, and message requests. Anyone
//! signed in can message anyone (`start_conversation`); from someone who
//! isn't your friend, it's a message request (see `models::conversation`).
//!
//! A conversation is a direct chat, a channel on no board: its messages go
//! through `api::chats` like any chat's.

use dioxus::prelude::*;
use uuid::Uuid;

use models::conversation::{ConversationSummary, InboxCounts};

#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor},
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{Found, OrInternal},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Your inbox, both folders, most recently active first. Requests you
/// declined are left out.
#[get("/api/conversations", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_conversations() -> Result<Vec<ConversationSummary>, HttpError> {
    db::direct::list(&state.db, user.0.id).await.or_internal()
}

/// Messages someone, opening a conversation with them if there isn't one.
/// Returns the conversation's id.
#[post("/api/conversations/start", user: CurrentUser, state: Extension<AppState>)]
pub async fn start_conversation(to: Uuid, body: String) -> Result<Uuid, HttpError> {
    Ok(actions::chats::start_direct(&Actor::app(&state, &user), to, &body).await?.0)
}

/// Your conversation with someone, if you have one.
#[get("/api/conversations/with/{other}", user: CurrentUser, state: Extension<AppState>)]
pub async fn conversation_with(other: Uuid) -> Result<Option<Uuid>, HttpError> {
    db::direct::with(&state.db, user.0.id, other).await.or_internal()
}

/// Moves a message request into your Messages, which lets its sender send
/// more.
#[post("/api/conversations/{id}/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_request(id: Uuid) -> Result<(), HttpError> {
    db::direct::accept(&state.db, id, user.0.id).await.found_or("no such conversation")
}

/// Hides a message request. Its sender isn't told, and can't send more.
#[post("/api/conversations/{id}/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_request(id: Uuid) -> Result<(), HttpError> {
    db::direct::decline(&state.db, id, user.0.id).await.found_or("no such message request")
}

/// The top bar's dots, Messages' and the inbox's; `None` when signed out.
#[get("/api/inbox/counts", user: MaybeUser, state: Extension<AppState>)]
pub async fn inbox_counts() -> Result<Option<InboxCounts>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    Ok(Some(db::inbox::counts(&state.db, user.id).await.or_internal()?))
}

/// Marks everything in the conversation read, for the unread counts.
#[post("/api/conversations/{id}/read", user: CurrentUser, state: Extension<AppState>)]
pub async fn mark_read(id: Uuid) -> Result<(), HttpError> {
    Ok(actions::chats::mark_read(&Actor::app(&state, &user), None, id).await?)
}
