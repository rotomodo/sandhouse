//! A board's channels: chatting in text channels, and talking in voice
//! channels. Members only, viewers included; the owner and admins make and
//! remove channels.
//!
//! Text is polled: the browser asks for new messages every so often. Being
//! in a voice channel is too: the browser checks in every few seconds
//! (`voice_heartbeat`), so someone whose tab closed drops out on their own.
//! The call itself runs over a websocket (`voice_call`), which passes WebRTC
//! setup between the browsers in the channel; the audio and screens go
//! browser to browser (see `models::voice`, `server::voice`).

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use crate::models::{
    channel::{Channel, ChannelKind, ChannelMessage},
    voice::{ToBrowser, ToServer},
};
use dioxus::fullstack::{WebSocketOptions, Websocket};

#[cfg(feature = "server")]
use crate::{
    api::boards::{ensure_can, ensure_member},
    models::{
        board::Permission,
        voice::{CALL_TIMEOUT_SECS, MAX_IN_CALL, MAX_SIGNAL_BYTES},
    },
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

/// The owner or an admin adds a channel. Text channel names are lowercased and dashed
/// (see `Channel::normalize_name`).
#[post("/api/boards/{board}/channels", user: CurrentUser, state: Extension<AppState>)]
pub async fn create_channel(board: Uuid, kind: ChannelKind, name: String) -> Result<Channel, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let name = Channel::normalize_name(kind, &name);
    Channel::validate_name(&name).map_err(bad_request)?;
    db::channels::create(&state.db, board, kind, &name).await.or_internal()
}

/// The owner or an admin removes a channel, and its messages with it.
#[post("/api/boards/{board}/channels/{channel}/delete", user: CurrentUser, state: Extension<AppState>)]
pub async fn delete_channel(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let deleted = db::channels::delete(&state.db, board, channel).await.or_internal()?;
    deleted.or_not_found("no such channel")?;
    state.voice.end(channel);
    Ok(())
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
    let joined = db::channels::join_voice(&state.db, channel, user.0.id).await.or_internal()?;
    if !joined {
        return Err(bad_request(format!("{} is full: a voice channel holds {MAX_IN_CALL} people", found.name)));
    }
    Ok(())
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
    db::channels::leave_voice(&state.db, channel, user.0.id).await.or_internal()?;
    state.voice.kick(channel, user.0.id);
    Ok(())
}

/// The call in a voice channel you've joined (`join_voice`): a websocket
/// that passes WebRTC setup between you and the others in it, and who's
/// muted or showing their screen. It opens with `ToBrowser::Welcome`, or
/// `Full`; ping it every `PING_SECS`. It closes once you're not in the
/// channel any more, as the board sees it.
#[get("/api/boards/{board}/channels/{channel}/voice/call", user: CurrentUser, state: Extension<AppState>)]
pub async fn voice_call(
    board: Uuid,
    channel: Uuid,
    options: WebSocketOptions,
) -> Result<Websocket<ToServer, ToBrowser>, HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    let found = db::channels::find(&state.db, board, channel).await.or_internal()?;
    let found = found.or_not_found("no such channel")?;
    (found.kind == ChannelKind::Voice).or_bad_request("that's a text channel")?;
    // Nobody listens in without showing up in the channel.
    let joined = db::channels::in_voice(&state.db, channel, user.0.id).await.or_internal()?;
    joined.or_bad_request("join the channel first")?;

    let me = user.0.id;
    Ok(options.on_upgrade(move |mut socket| async move {
        use std::time::Duration;
        use tokio::time::{Instant, sleep_until};

        let hub = state.voice.clone();
        let Some(mut entered) = hub.enter(channel, me) else {
            let _ = socket.send(ToBrowser::Full).await;
            return;
        };
        let welcome = ToBrowser::Welcome { you: me, ice: state.ice_servers.to_vec(), peers: entered.peers.clone() };
        let timeout = Duration::from_secs(CALL_TIMEOUT_SECS);
        let mut deadline = Instant::now() + timeout;
        let mut open = socket.send(welcome).await.is_ok();
        while open {
            tokio::select! {
                msg = socket.recv() => {
                    deadline = Instant::now() + timeout;
                    match msg {
                        Ok(ToServer::Signal { to, data }) if data.len() <= MAX_SIGNAL_BYTES => {
                            hub.signal(channel, me, to, data);
                        }
                        Ok(ToServer::Signal { .. }) => {}
                        Ok(ToServer::Media { muted, sharing }) => hub.media(channel, me, entered.id, muted, sharing),
                        Ok(ToServer::Ping) => {
                            // Still in the channel? Left it, timed out or
                            // been taken off the board: hang up.
                            let still = db::channels::in_voice(&state.db, channel, me).await.unwrap_or(true);
                            open = still && socket.send(ToBrowser::Pong).await.is_ok();
                        }
                        Err(_) => open = false,
                    }
                }
                out = entered.rx.recv() => match out {
                    Some(msg) => {
                        let replaced = msg == ToBrowser::Replaced;
                        open = socket.send(msg).await.is_ok() && !replaced;
                    }
                    // Kicked, or the channel's gone.
                    None => open = false,
                },
                _ = sleep_until(deadline) => open = false,
            }
        }
        hub.leave(channel, me, entered.id);
    }))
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
