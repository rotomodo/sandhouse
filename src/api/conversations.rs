//! Direct messages. Anyone signed in can message anyone
//! (`start_conversation`); from someone who isn't your friend, it's a
//! message request (see `models::conversation`). Accepting a response to
//! your post (`responses::accept_response`) opens one too.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::conversation::{ConversationSummary, InboxCounts, Message};

#[cfg(feature = "server")]
use crate::api::safety::ensure_not_blocked;
#[cfg(feature = "server")]
use crate::server::{
    auth::session::{CurrentUser, MaybeUser},
    db,
    error::{OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Messages per page of `list_messages`.
pub const PAGE_SIZE: i64 = 50;

/// Your inbox, both folders, most recently active first. Requests you
/// declined are left out.
#[get("/api/conversations", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_conversations() -> Result<Vec<ConversationSummary>, HttpError> {
    db::conversations::list(&state.db, user.0.id).await.or_internal()
}

#[get("/api/conversations/{id}", user: CurrentUser, state: Extension<AppState>)]
pub async fn get_conversation(id: Uuid) -> Result<ConversationSummary, HttpError> {
    let conversation = db::conversations::find(&state.db, user.0.id, id).await.or_internal()?;
    conversation.or_not_found("no such conversation")
}

/// Newest first. For older messages, pass the oldest one's `created_at` as
/// `before`.
#[get("/api/conversations/{id}/messages?before", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_messages(id: Uuid, before: Option<DateTime<Utc>>) -> Result<Vec<Message>, HttpError> {
    ensure_member(&state, id, user.0.id).await?;
    db::conversations::messages(&state.db, id, before, PAGE_SIZE)
        .await
        .or_internal()
}

#[post("/api/conversations/{id}/messages", user: CurrentUser, state: Extension<AppState>)]
pub async fn send_message(id: Uuid, body: String) -> Result<Message, HttpError> {
    user.require_verified()?;
    let body = body.trim();
    Message::validate_body(body).map_err(bad_request)?;
    send_checked(&state, id, user.0.id, body).await
}

/// Messages someone, opening a conversation with them if there isn't one.
/// Returns the conversation's id.
#[post("/api/conversations/start", user: CurrentUser, state: Extension<AppState>)]
pub async fn start_conversation(to: Uuid, body: String) -> Result<Uuid, HttpError> {
    user.require_verified()?;
    let body = body.trim();
    Message::validate_body(body).map_err(bad_request)?;
    (to != user.0.id).or_bad_request("that's you")?;
    let exists = db::users::find_by_id(&state.db, to).await.or_internal()?.is_some();
    exists.or_not_found("no such user")?;
    ensure_not_blocked(&state, user.0.id, to).await?;

    let id = db::conversations::open_direct(&state.db, user.0.id, to).await.or_internal()?;
    send_checked(&state, id, user.0.id, body).await?;
    Ok(id)
}

/// Your conversation with someone, if you have one.
#[get("/api/conversations/with/{other}", user: CurrentUser, state: Extension<AppState>)]
pub async fn conversation_with(other: Uuid) -> Result<Option<Uuid>, HttpError> {
    db::conversations::direct_with(&state.db, user.0.id, other).await.or_internal()
}

/// Moves a message request into your Messages, which lets its sender send
/// more.
#[post("/api/conversations/{id}/accept", user: CurrentUser, state: Extension<AppState>)]
pub async fn accept_request(id: Uuid) -> Result<(), HttpError> {
    let accepted = db::conversations::accept(&state.db, id, user.0.id).await.or_internal()?;
    accepted.or_not_found("no such conversation")
}

/// Hides a message request. Its sender isn't told, and can't send more.
#[post("/api/conversations/{id}/decline", user: CurrentUser, state: Extension<AppState>)]
pub async fn decline_request(id: Uuid) -> Result<(), HttpError> {
    let declined = db::conversations::decline(&state.db, id, user.0.id).await.or_internal()?;
    declined.or_not_found("no such message request")
}

/// The top bar's dots, Messages' and the inbox's; `None` when signed out.
#[get("/api/inbox/counts", user: MaybeUser, state: Extension<AppState>)]
pub async fn inbox_counts() -> Result<Option<InboxCounts>, HttpError> {
    let Some(user) = user.0 else {
        return Ok(None);
    };
    let mut counts = db::conversations::counts(&state.db, user.id).await.or_internal()?;
    counts.friend_requests = db::friends::incoming_count(&state.db, user.id).await.or_internal()?;
    let busy = db::inbox::busy_channels(&state.db, user.id).await.or_internal()?;
    counts.inbox = db::inbox::unread(&state.db, user.id).await.or_internal()? + busy.len() as i64;
    Ok(Some(counts))
}

/// Marks everything in the conversation read, for the unread counts.
#[post("/api/conversations/{id}/read", user: CurrentUser, state: Extension<AppState>)]
pub async fn mark_read(id: Uuid) -> Result<(), HttpError> {
    db::conversations::mark_read(&state.db, id, user.0.id).await.or_internal()
}

/// Sends if `sender` may: 404 unless they're in the conversation, 403 while
/// their message request is waiting.
#[cfg(feature = "server")]
async fn send_checked(state: &AppState, conversation: Uuid, sender: Uuid, body: &str) -> Result<Message, HttpError> {
    let allowed = db::conversations::can_send(&state.db, conversation, sender).await.or_internal()?;
    let allowed = allowed.or_not_found("no such conversation")?;
    let blocked = db::blocks::in_conversation(&state.db, conversation, sender).await.or_internal()?;
    (!blocked).or_forbidden("you can't message this person")?;
    allowed.or_forbidden("your message request hasn't been accepted yet")?;
    db::conversations::send(&state.db, conversation, sender, body).await.or_internal()
}

/// 404 unless `user` is in the conversation; other people's look missing.
#[cfg(feature = "server")]
async fn ensure_member(state: &AppState, conversation: Uuid, user: Uuid) -> Result<(), HttpError> {
    let member = db::conversations::is_member(&state.db, conversation, user)
        .await
        .or_internal()?;
    member.or_not_found("no such conversation")
}
