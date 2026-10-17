//! A board's channels: chatting in text channels, and being in a voice
//! channel (presence only for now: who's in, who's muted; no audio). Members
//! only; the owner makes and removes channels.
//!
//! Nothing is pushed: the browser polls for new messages, and checks in
//! every few seconds while it's in a voice channel (`voice_heartbeat`), so
//! someone whose tab closed drops out on their own.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::channel::{Channel, ChannelKind, ChannelMessage};

#[cfg(feature = "server")]
use crate::{
    api::boards::ensure_member,
    models::board::Membership,
    server::{
        auth::session::CurrentUser,
        db,
        error::{OrInternal, bad_request},
        state::AppState,
    },
};
#[cfg(feature = "server")]
use axum::Extension;

/// Messages per page of `list_channel_messages`.
pub const PAGE_SIZE: i64 = 50;

/// The owner adds a channel. Text channel names are lowercased and dashed
/// (see `Channel::normalize_name`).
#[post("/api/boards/{board}/channels", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_channel(board: Uuid, kind: ChannelKind, name: String) -> Result<Channel, HttpError> {
    user.require_verified()?;
    let membership = ensure_member(&state, board, user.0.id).await?;
    (membership == Membership::Owner).or_forbidden("only the board's owner can add channels")?;
    let name = Channel::normalize_name(kind, &name);
    Channel::validate_name(&name).map_err(bad_request)?;
    db::channels::create(&state.db, board, kind, &name).await.or_internal()
}

/// The owner removes a channel, and its messages with it.
#[post("/api/boards/{board}/channels/{channel}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_channel(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    let membership = ensure_member(&state, board, user.0.id).await?;
    (membership == Membership::Owner).or_forbidden("only the board's owner can remove channels")?;
    let deleted = db::channels::delete(&state.db, board, channel).await.or_internal()?;
    deleted.or_not_found("no such channel")
}

/// Newest first. For older messages, pass the oldest one's `created_at` as
/// `before` and its id as `before_id`. The newest page marks the channel
/// read.
#[get("/api/boards/{board}/channels/{channel}/messages?before&before_id", user: CurrentUser, state: Extension<AppState>)]
pub async fn list_channel_messages(
    board: Uuid,
    channel: Uuid,
    before: Option<DateTime<Utc>>,
    before_id: Option<Uuid>,
) -> Result<Vec<ChannelMessage>, HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    let before = before.zip(before_id);
    // The newest page is what's on screen: read, as far as the inbox's
    // busy channels go.
    if before.is_none() {
        db::channels::mark_read(&state.db, channel, user.0.id).await.or_internal()?;
    }
    db::channels::messages(&state.db, channel, before, PAGE_SIZE).await.or_internal()
}

#[post("/api/boards/{board}/channels/{channel}/messages", user: CurrentUser, state: Extension<AppState>)]
pub async fn send_channel_message(board: Uuid, channel: Uuid, body: String) -> Result<ChannelMessage, HttpError> {
    user.require_verified()?;
    let body = body.trim();
    ChannelMessage::validate_body(body).map_err(bad_request)?;
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::mark_read(&state.db, channel, user.0.id).await.or_internal()?;
    db::channels::send(&state.db, channel, user.0.id, body).await.or_internal()
}

/// Deletes one of your own messages.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_channel_message(board: Uuid, channel: Uuid, message: Uuid) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    let deleted = db::channels::delete_message(&state.db, channel, message, user.0.id).await.or_internal()?;
    deleted.or_not_found("no such message of yours")
}

/// Puts you in a voice channel, and out of any other you're in.
#[post("/api/boards/{board}/channels/{channel}/voice/join", user: CurrentUser, state: Extension<AppState>)]
pub async fn join_voice(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    user.require_verified()?;
    ensure_member(&state, board, user.0.id).await?;
    let found = db::channels::find(&state.db, board, channel).await.or_internal()?;
    let found = found.or_not_found("no such channel")?;
    (found.kind == ChannelKind::Voice).or_bad_request("that's a text channel")?;
    db::channels::join_voice(&state.db, channel, user.0.id).await.or_internal()
}

/// Checking in while you're in a voice channel, with whether you're muted.
/// False once you're no longer in it (you joined another, say, in another
/// tab): stop checking in.
///
/// No membership check: there's only a row to update if joining passed one.
#[post("/api/voice/{channel}/heartbeat", user: CurrentUser, state: Extension<AppState>)]
pub async fn voice_heartbeat(channel: Uuid, muted: bool) -> Result<bool, HttpError> {
    db::channels::voice_heartbeat(&state.db, channel, user.0.id, muted).await.or_internal()
}

/// Takes you out of a voice channel (joining another already did).
#[post("/api/voice/{channel}/leave", user: CurrentUser, state: Extension<AppState>)]
pub async fn leave_voice(channel: Uuid) -> Result<(), HttpError> {
    db::channels::leave_voice(&state.db, channel, user.0.id).await.or_internal()
}

/// 404 unless `channel` is a text channel on `board`; 403 unless `user` is
/// on the board.
#[cfg(feature = "server")]
async fn ensure_text_channel(state: &AppState, board: Uuid, channel: Uuid, user: Uuid) -> Result<(), HttpError> {
    ensure_member(state, board, user).await?;
    let found = db::channels::find(&state.db, board, channel).await.or_internal()?;
    let found = found.or_not_found("no such channel")?;
    (found.kind == ChannelKind::Text).or_bad_request("that's a voice channel")?;
    Ok(())
}
