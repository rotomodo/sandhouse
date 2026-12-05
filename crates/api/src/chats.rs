//! Chatting in any chat by its id alone: a board's text channel or chat,
//! or a direct chat between two people (on no board), each action checked
//! by `actions::Actor::chat`. A direct chat's own answer, with who it's
//! with and its message request, is `direct_chat`.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use dioxus::fullstack::FileStream;
use models::{
    channel::{ChannelFile, ChannelMessage, ChannelThread, ChatOpen},
    conversation::DirectChat,
};

#[cfg(feature = "server")]
use axum::Extension;
#[cfg(feature = "server")]
use backend::{
    actions::{self, Actor, chats::ChatNeed},
    auth::session::BoardUser,
    db,
    error::Found,
    state::AppState,
};

/// A direct chat: the chat itself, and where it stands for you (who it's
/// with, its folder, a request).
#[get("/api/chats/direct/{chat}", user: BoardUser, state: Extension<AppState>)]
pub async fn direct_chat(chat: Uuid) -> Result<DirectChat, HttpError> {
    let found = Actor::app(&state, &user).chat(None, chat, ChatNeed::Read).await?;
    (found.direct.is_some()).or_not_found("no such conversation")?;
    let summary = db::direct::find(&state.db, user.0.id, chat).await.found_or("no such conversation")?;
    Ok(DirectChat { channel: found.channel, summary })
}

/// Newest first, a page (`channels::PAGE_SIZE`) at a time. For older ones,
/// pass the oldest one's `created_at` as `before` and its id as
/// `before_id`. The newest page marks the chat read.
#[get("/api/chats/{chat}/messages?before&before_id", user: BoardUser, state: Extension<AppState>)]
pub async fn chat_messages(
    chat: Uuid,
    before: Option<DateTime<Utc>>,
    before_id: Option<Uuid>,
) -> Result<Vec<ChannelMessage>, HttpError> {
    Ok(actions::chats::messages(&Actor::app(&state, &user), None, chat, before.zip(before_id)).await?)
}

/// A message, or with `thread`, a reply under that message, with `files`
/// (yours, uploaded here with `upload_chat_file` and not sent yet) in that
/// order. Its text may be empty when there are files.
#[post("/api/chats/{chat}/messages", user: BoardUser, state: Extension<AppState>)]
pub async fn send_chat_message(
    chat: Uuid,
    body: String,
    files: Vec<Uuid>,
    thread: Option<Uuid>,
) -> Result<ChannelMessage, HttpError> {
    Ok(actions::chats::send(&Actor::app(&state, &user), None, chat, thread, &body, &files).await?)
}

/// The chat as it opens, in one answer (`ChatOpen`): when you'd last read
/// it, its newest page, and with `thread`, that thread. Marks it (and the
/// thread) read. `chat_read_at`, `chat_messages` and `chat_thread` stay for
/// apps from before.
#[get("/api/chats/{chat}/open?thread", user: BoardUser, state: Extension<AppState>)]
pub async fn open_chat(chat: Uuid, thread: Option<Uuid>) -> Result<ChatOpen, HttpError> {
    Ok(actions::chats::open(&Actor::app(&state, &user), None, chat, thread, true).await?)
}

/// `open_chat` without the thread, leaving it unread: to have it ready
/// before it's opened.
#[get("/api/chats/{chat}/peek", user: BoardUser, state: Extension<AppState>)]
pub async fn peek_chat(chat: Uuid) -> Result<ChatOpen, HttpError> {
    Ok(actions::chats::open(&Actor::app(&state, &user), None, chat, None, false).await?)
}

/// When you last read it, if ever, before opening it now: where its "New"
/// line goes. Ask before `chat_messages`, which marks it read.
#[get("/api/chats/{chat}/read-at", user: BoardUser, state: Extension<AppState>)]
pub async fn chat_read_at(chat: Uuid) -> Result<Option<DateTime<Utc>>, HttpError> {
    Ok(actions::chats::read_at(&Actor::app(&state, &user), None, chat).await?)
}

/// Says you're typing, for `TYPING_SECS`.
#[post("/api/chats/{chat}/typing", user: BoardUser, state: Extension<AppState>)]
pub async fn set_chat_typing(chat: Uuid) -> Result<(), HttpError> {
    Ok(actions::chats::typing(&Actor::app(&state, &user), None, chat).await?)
}

/// Who else is typing, longest first.
#[get("/api/chats/{chat}/typing", user: BoardUser, state: Extension<AppState>)]
pub async fn chat_typing(chat: Uuid) -> Result<Vec<Uuid>, HttpError> {
    Ok(actions::chats::typing_now(&Actor::app(&state, &user), None, chat).await?)
}

/// A thread: the message it's under and its replies. Opening it marks it
/// read.
#[get("/api/chats/{chat}/threads/{thread}", user: BoardUser, state: Extension<AppState>)]
pub async fn chat_thread(chat: Uuid, thread: Uuid) -> Result<ChannelThread, HttpError> {
    Ok(actions::chats::thread(&Actor::app(&state, &user), None, chat, thread).await?)
}

/// Uploads a file (a picture or anything else, up to
/// `ChannelFile::MAX_BYTES`) to send here: the body is the file itself,
/// `name` what it's called. It waits, seen only by you, until a message
/// takes it (`send_chat_message`); one that isn't sent within a day goes.
/// Pictures are redrawn (see `backend::files`).
#[post("/api/chats/{chat}/files?name", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_chat_file(chat: Uuid, name: String, file: FileStream) -> Result<ChannelFile, HttpError> {
    crate::channels::upload_file(&state, &user, None, chat, name, file).await
}

/// Takes back a file you uploaded here and haven't sent.
#[post("/api/chats/{chat}/files/{file}/discard", user: BoardUser, state: Extension<AppState>)]
pub async fn discard_chat_file(chat: Uuid, file: Uuid) -> Result<(), HttpError> {
    Ok(actions::chats::discard_file(&Actor::app(&state, &user), None, chat, file).await?)
}

/// Changes the text of one of your messages.
#[post("/api/chats/{chat}/messages/{message}/edit", user: BoardUser, state: Extension<AppState>)]
pub async fn edit_chat_message(chat: Uuid, message: Uuid, body: String) -> Result<(), HttpError> {
    Ok(actions::chats::edit(&Actor::app(&state, &user), None, chat, message, &body).await?)
}

/// Deletes one of your messages. Taking back a message request's one
/// message takes back the request.
#[post("/api/chats/{chat}/messages/{message}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_chat_message(chat: Uuid, message: Uuid) -> Result<(), HttpError> {
    Ok(actions::chats::delete(&Actor::app(&state, &user), None, chat, message).await?)
}

/// Reacts to a message with `emoji`.
#[post("/api/chats/{chat}/messages/{message}/reactions", user: BoardUser, state: Extension<AppState>)]
pub async fn add_chat_reaction(chat: Uuid, message: Uuid, emoji: String) -> Result<(), HttpError> {
    Ok(actions::chats::react(&Actor::app(&state, &user), None, chat, message, &emoji).await?)
}

/// Takes your `emoji` reaction off a message.
#[post("/api/chats/{chat}/messages/{message}/reactions/remove", user: BoardUser, state: Extension<AppState>)]
pub async fn remove_chat_reaction(chat: Uuid, message: Uuid, emoji: String) -> Result<(), HttpError> {
    Ok(actions::chats::unreact(&Actor::app(&state, &user), None, chat, message, &emoji).await?)
}

/// Pins a message, or with `pinned` false, takes it off.
#[post("/api/chats/{chat}/messages/{message}/pin", user: BoardUser, state: Extension<AppState>)]
pub async fn pin_chat_message(chat: Uuid, message: Uuid, pinned: bool) -> Result<(), HttpError> {
    Ok(actions::chats::pin(&Actor::app(&state, &user), None, chat, message, pinned).await?)
}

/// Its pinned messages, the last pinned first.
#[get("/api/chats/{chat}/pins", user: BoardUser, state: Extension<AppState>)]
pub async fn chat_pins(chat: Uuid) -> Result<Vec<ChannelMessage>, HttpError> {
    Ok(actions::chats::pins(&Actor::app(&state, &user), None, chat).await?)
}

/// Its messages that match `text`, thread replies too, newest first: at
/// most `ChatSearch::LIMIT`.
#[get("/api/chats/{chat}/search?text", user: BoardUser, state: Extension<AppState>)]
pub async fn search_chat(chat: Uuid, text: String) -> Result<Vec<ChannelMessage>, HttpError> {
    Ok(actions::chats::search(&Actor::app(&state, &user), None, chat, &text).await?)
}
