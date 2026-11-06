//! A board's channels: chatting in text channels, and talking in voice
//! channels. Members only, viewers included; the owner and admins make and
//! remove channels. A text channel can be for chosen members only, and
//! any member can start a chat with others (`start_chat`), which is a
//! members-only channel without a name; nobody else on the board finds,
//! reads or hears about either.
//!
//! Files go up one at a time (`upload_channel_file`), to R2 or Postgres
//! (`backend::files`, under the board's prefix), and wait for the message that takes them
//! (`send_channel_message_with_files`); they're served at
//! `ChannelFile::url`, to those who see the channel.
//!
//! New text messages reach the browser through the gateway
//! (`api::gateway`), which tells it to fetch again; it still asks every so
//! often in case a notice goes missing. Being in a voice channel is
//! polled: the browser checks in every few seconds (`voice_heartbeat`), so
//! someone whose tab closed drops out on their own. The call itself runs
//! over a websocket (`voice_call`), which passes WebRTC setup between the
//! browsers in the channel; the audio and screens go browser to browser
//! (see `models::voice`, `backend::voice`).

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    channel::{Channel, ChannelFile, ChannelKind, ChannelMessage, ChannelThread},
    notify::NotifyLevel,
    voice::{ToBrowser, ToServer},
};
use dioxus::fullstack::{FileStream, WebSocketOptions, Websocket};

#[cfg(feature = "server")]
use crate::boards::{ensure_can, ensure_member};
#[cfg(feature = "server")]
use models::{
    board::Permission,
    channel::{Reaction, too_many_pins},
    voice::{CALL_TIMEOUT_SECS, MAX_IN_CALL, MAX_SIGNAL_BYTES},
};
#[cfg(feature = "server")]
use backend::{
    auth::session::{BoardUser, CurrentUser},
    db,
    error::{Found, OrInternal, bad_request},
    state::AppState,
};
#[cfg(feature = "server")]
use axum::Extension;

/// Messages per page of `list_channel_messages`.
pub const PAGE_SIZE: i64 = 50;

/// The owner or an admin adds a channel. Text channel names are lowercased and dashed
/// (see `Channel::normalize_name`).
#[post("/api/boards/{board}/channels", user: BoardUser, state: Extension<AppState>)]
pub async fn create_channel(board: Uuid, kind: ChannelKind, name: String) -> Result<Channel, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let name = Channel::normalize_name(kind, &name);
    Channel::validate_name(&name).map_err(bad_request)?;
    db::channels::create(&state.db, board, kind, &name).await.or_internal()
}

/// A text channel only `members` see, and you. Takes the permission
/// adding channels does.
#[post("/api/boards/{board}/channels/private", user: BoardUser, state: Extension<AppState>)]
pub async fn create_private_channel(board: Uuid, name: String, members: Vec<Uuid>) -> Result<Channel, HttpError> {
    user.require_verified()?;
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let name = Channel::normalize_name(ChannelKind::Text, &name);
    Channel::validate_name(&name).map_err(bad_request)?;
    (members.len() <= Channel::MAX_MEMBERS).or_bad_request("that's too many members for one channel")?;
    db::channels::create_members_only(&state.db, board, &name, user.0.id, &members, false).await.or_internal()
}

/// A chat with `members` of the board, which any member can start: the
/// one already among just you and them, if there is one.
#[post("/api/boards/{board}/chats", user: BoardUser, state: Extension<AppState>)]
pub async fn start_chat(board: Uuid, members: Vec<Uuid>) -> Result<Channel, HttpError> {
    start(&state, &user, board, members, String::new()).await
}

/// A chat with `members` of the board, called `name`: always a new one,
/// even among people who already have a chat. An empty name is
/// `start_chat`. (Apps from before chats had names only know that one.)
#[post("/api/boards/{board}/chats/named", user: BoardUser, state: Extension<AppState>)]
pub async fn start_named_chat(board: Uuid, members: Vec<Uuid>, name: String) -> Result<Channel, HttpError> {
    start(&state, &user, board, members, name).await
}

/// `start_chat` and `start_named_chat`.
#[cfg(feature = "server")]
async fn start(state: &AppState, user: &BoardUser, board: Uuid, members: Vec<Uuid>, name: String) -> Result<Channel, HttpError> {
    user.require_verified()?;
    ensure_member(state, board, user.0.id).await?;
    let name = Channel::normalize_chat_name(&name);
    Channel::validate_chat_name(&name).map_err(bad_request)?;
    let me = user.0.id;
    let mut members: Vec<Uuid> = members.into_iter().filter(|member| *member != me).collect();
    members.sort_unstable();
    members.dedup();
    (!members.is_empty()).or_bad_request("choose who to chat with")?;
    // `<`, not `<=`: the starter joins too, and isn't in `members`.
    (members.len() < Channel::MAX_MEMBERS).or_bad_request("that's too many people for one chat")?;
    // An unnamed chat among the same people opens again; a named one is
    // always new (`chat_among` only finds unnamed ones).
    if name.is_empty() {
        let mut everyone = members.clone();
        everyone.push(me);
        if let Some(id) = db::channels::chat_among(&state.db, board, &everyone).await.or_internal()? {
            return db::channels::find(&state.db, board, id).await.found_or("no such chat");
        }
    }
    let chat = db::channels::create_members_only(&state.db, board, &name, me, &members, true).await.or_internal()?;
    // Someone named isn't on the board: no chat with nobody.
    if chat.members.as_ref().is_none_or(|list| list.len() < 2) {
        db::channels::delete(&state.db, board, chat.id).await.or_internal()?;
        return Err(bad_request("they aren't members of this board".to_owned()));
    }
    Ok(chat)
}

/// Names a chat you're in, for everyone in it; an empty name goes back to
/// who's in it.
#[post("/api/boards/{board}/chats/{channel}/rename", user: BoardUser, state: Extension<AppState>)]
pub async fn rename_chat(board: Uuid, channel: Uuid, name: String) -> Result<Channel, HttpError> {
    user.require_verified()?;
    let found = ensure_on(&state, board, channel, user.0.id).await?;
    found.is_chat.or_bad_request("that's a channel, not a chat")?;
    let name = Channel::normalize_chat_name(&name);
    Channel::validate_chat_name(&name).map_err(bad_request)?;
    db::channels::rename_chat(&state.db, board, channel, &name).await.or_internal()?;
    db::channels::find(&state.db, board, channel).await.found_or("no such chat")
}

/// Who's on a text channel: `members` and you. A channel the whole board
/// saw becomes theirs only. Takes the permission adding channels does, and
/// being on it.
#[post("/api/boards/{board}/channels/{channel}/members", user: BoardUser, state: Extension<AppState>)]
pub async fn set_channel_members(board: Uuid, channel: Uuid, members: Vec<Uuid>) -> Result<Channel, HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let found = ensure_on(&state, board, channel, user.0.id).await?;
    (found.kind == ChannelKind::Text && !found.is_chat).or_bad_request("only a text channel has members to choose")?;
    (members.len() <= Channel::MAX_MEMBERS).or_bad_request("that's too many members for one channel")?;
    if found.members.is_some() {
        db::channels::set_members(&state.db, board, channel, user.0.id, &members).await.or_internal()?;
    } else {
        db::channels::make_members_only(&state.db, board, channel, user.0.id, &members).await.or_internal()?;
    }
    db::channels::find(&state.db, board, channel).await.found_or("no such channel")
}

/// Opens a members-only channel to the whole board, earlier messages
/// and all. Takes the permission adding channels does, and being on it.
#[post("/api/boards/{board}/channels/{channel}/open", user: BoardUser, state: Extension<AppState>)]
pub async fn open_channel_to_board(board: Uuid, channel: Uuid) -> Result<Channel, HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    let found = ensure_on(&state, board, channel, user.0.id).await?;
    (!found.is_chat).or_bad_request("a chat is only for the people in it")?;
    db::channels::make_whole_board(&state.db, board, channel).await.or_internal()?;
    db::channels::find(&state.db, board, channel).await.found_or("no such channel")
}

/// Adds `members` of the board to a chat you're in.
#[post("/api/boards/{board}/chats/{channel}/add", user: BoardUser, state: Extension<AppState>)]
pub async fn add_to_chat(board: Uuid, channel: Uuid, members: Vec<Uuid>) -> Result<Channel, HttpError> {
    user.require_verified()?;
    let found = ensure_on(&state, board, channel, user.0.id).await?;
    found.is_chat.or_bad_request("that's a channel, not a chat")?;
    let count = found.members.as_ref().map_or(0, Vec::len);
    (count + members.len() <= Channel::MAX_MEMBERS).or_bad_request("that's too many people for one chat")?;
    db::channels::add_to_chat(&state.db, board, channel, &members).await.or_internal()?;
    db::channels::find(&state.db, board, channel).await.found_or("no such chat")
}

/// Leaves a private channel or chat; a chat nobody's left in goes.
#[post("/api/boards/{board}/channels/{channel}/leave", user: BoardUser, state: Extension<AppState>)]
pub async fn leave_channel(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    ensure_on(&state, board, channel, user.0.id).await?;
    db::channels::leave(&state.db, board, channel, user.0.id).await.or_internal()?.or_bad_request("you're not in it")?;
    Ok(())
}

/// The owner or an admin removes a channel, and its messages with it.
/// Only one they see.
#[post("/api/boards/{board}/channels/{channel}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_channel(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    ensure_can(&state, board, user.0.id, Permission::Channels).await?;
    ensure_on(&state, board, channel, user.0.id).await?;
    db::channels::delete(&state.db, board, channel).await.found_or("no such channel")?;
    state.voice.end(channel);
    Ok(())
}

/// Newest first. For older messages, pass the oldest one's `created_at` as
/// `before` and its id as `before_id`. The newest page marks the channel
/// read.
#[get("/api/boards/{board}/channels/{channel}/messages?before&before_id", user: BoardUser, state: Extension<AppState>)]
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

/// A message of text alone. Apps from before files could be sent use this;
/// `send_channel_message_with_files` is the same with files.
#[post("/api/boards/{board}/channels/{channel}/messages", user: BoardUser, state: Extension<AppState>)]
pub async fn send_channel_message(board: Uuid, channel: Uuid, body: String) -> Result<ChannelMessage, HttpError> {
    send_message(&state, &user, board, channel, None, &body, &[]).await
}

/// A message with `files` on it, in that order: yours, uploaded to this
/// channel (`upload_channel_file`) and not sent yet. Its text may be empty
/// when there are files.
#[post("/api/boards/{board}/channels/{channel}/messages/with-files", user: BoardUser, state: Extension<AppState>)]
pub async fn send_channel_message_with_files(
    board: Uuid,
    channel: Uuid,
    body: String,
    files: Vec<Uuid>,
) -> Result<ChannelMessage, HttpError> {
    send_message(&state, &user, board, channel, None, &body, &files).await
}

/// When you last read the channel, if ever, before opening it now: where
/// its "New" line goes. Ask before `list_channel_messages`, which marks it
/// read.
#[get("/api/boards/{board}/channels/{channel}/read-at", user: BoardUser, state: Extension<AppState>)]
pub async fn channel_read_at(board: Uuid, channel: Uuid) -> Result<Option<DateTime<Utc>>, HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::read_at(&state.db, channel, user.0.id).await.or_internal()
}

/// Says you're typing in the channel, for `TYPING_SECS`.
#[post("/api/boards/{board}/channels/{channel}/typing", user: BoardUser, state: Extension<AppState>)]
pub async fn set_channel_typing(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::typing(&state.db, channel, user.0.id).await.or_internal()
}

/// Who else is typing in the channel, longest first.
#[get("/api/boards/{board}/channels/{channel}/typing", user: BoardUser, state: Extension<AppState>)]
pub async fn channel_typing(board: Uuid, channel: Uuid) -> Result<Vec<Uuid>, HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::typing_now(&state.db, channel, user.0.id).await.or_internal()
}

/// A message under `thread`, a message in the channel that isn't a reply
/// itself, with `files` as `send_channel_message_with_files` takes them.
/// Those in the thread hear of it, not the whole channel.
#[post("/api/boards/{board}/channels/{channel}/threads/{thread}/replies", user: BoardUser, state: Extension<AppState>)]
pub async fn send_channel_reply(
    board: Uuid,
    channel: Uuid,
    thread: Uuid,
    body: String,
    files: Vec<Uuid>,
) -> Result<ChannelMessage, HttpError> {
    send_message(&state, &user, board, channel, Some(thread), &body, &files).await
}

/// A thread: the message it's under and its replies. Opening it marks it
/// read, so its replies leave your inbox.
#[get("/api/boards/{board}/channels/{channel}/threads/{thread}", user: BoardUser, state: Extension<AppState>)]
pub async fn channel_thread(board: Uuid, channel: Uuid, thread: Uuid) -> Result<ChannelThread, HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    let (root, replies) = db::channels::thread(&state.db, channel, thread).await.found_or("no such thread")?;
    db::channels::mark_thread_read(&state.db, thread, user.0.id).await.or_internal()?;
    Ok(ChannelThread { root, replies })
}

#[cfg(feature = "server")]
async fn send_message(
    state: &AppState,
    user: &BoardUser,
    board: Uuid,
    channel: Uuid,
    thread: Option<Uuid>,
    body: &str,
    files: &[Uuid],
) -> Result<ChannelMessage, HttpError> {
    user.require_verified()?;
    let body = body.trim();
    let mut files = files.to_vec();
    let mut seen = std::collections::HashSet::new();
    files.retain(|file| seen.insert(*file));
    ChannelMessage::validate(body, files.len()).map_err(bad_request)?;
    ensure_text_channel(state, board, channel, user.0.id).await?;
    // Writing in the channel is reading it; a reply marks its thread read
    // (`send_in`).
    if thread.is_none() {
        db::channels::mark_read(&state.db, channel, user.0.id).await.or_internal()?;
    }
    match db::channels::send_in(&state.db, channel, thread, user.0.id, body, &files).await.or_internal()? {
        Ok(sent) => Ok(sent),
        Err(db::channels::NotSent::Files) => {
            Err(bad_request("a file is gone or was already sent; attach it again".into()))
        }
        Err(db::channels::NotSent::Thread) => Err(bad_request("that message can't be replied to".into())),
    }
}

/// Uploads a file (a picture or anything else, up to
/// `ChannelFile::MAX_BYTES`) to send in this channel: the body is the file
/// itself, `name` what it's called. It waits, seen only by you, until a
/// message takes it (`send_channel_message_with_files`); one that isn't
/// sent within a day goes. Pictures are redrawn (see `backend::files`).
#[post("/api/boards/{board}/channels/{channel}/files?name", user: BoardUser, state: Extension<AppState>)]
pub async fn upload_channel_file(board: Uuid, channel: Uuid, name: String, file: FileStream) -> Result<ChannelFile, HttpError> {
    use backend::{files, images};

    user.require_verified()?;
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    let recent = db::channel_files::uploaded_last_hour(&state.db, user.0.id).await.or_internal()?;
    if recent >= ChannelFile::HOURLY_LIMIT {
        return Err(HttpError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "that's a lot of files for one hour; try again later",
        ));
    }
    let upload = images::read_upload(file, ChannelFile::MAX_BYTES).await?;
    (!upload.is_empty()).or_bad_request("that file is empty")?;
    let prepared = files::prepare(&name, upload).await?;

    let id = Uuid::new_v4();
    let key = files::keys::channel_file(board, channel, id);
    state.files.put(&key, &prepared.content_type, prepared.data.clone()).await?;
    let made = db::channel_files::create(&state.db, id, channel, user.0.id, &prepared, &key).await;
    if made.is_err() {
        state.files.discard(&key).await;
    }
    made.or_internal()
}

/// Takes back a file you uploaded here and haven't sent.
#[post("/api/boards/{board}/channels/{channel}/files/{file}/discard", user: BoardUser, state: Extension<AppState>)]
pub async fn discard_channel_file(board: Uuid, channel: Uuid, file: Uuid) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channel_files::discard(&state.db, channel, file, user.0.id).await.found_or("no such file waiting to be sent")
}

/// Changes the text of one of your own messages; it shows as edited. Its
/// text may be empty only if it has files.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/edit", user: BoardUser, state: Extension<AppState>)]
pub async fn edit_channel_message(board: Uuid, channel: Uuid, message: Uuid, body: String) -> Result<(), HttpError> {
    user.require_verified()?;
    let body = body.trim();
    if !body.is_empty() {
        ChannelMessage::validate_body(body).map_err(bad_request)?;
    }
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::edit_message(&state.db, channel, message, user.0.id, body)
        .await
        .found_or("no such message of yours, or it would be left empty")
}

/// Deletes one of your own messages.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/delete", user: BoardUser, state: Extension<AppState>)]
pub async fn delete_channel_message(board: Uuid, channel: Uuid, message: Uuid) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::delete_message(&state.db, channel, message, user.0.id).await.found_or("no such message of yours")
}

/// Reacts to a message with `emoji` (one emoji: `Reaction::clean`), or
/// again with one it has already: up to `Reaction::MAX_PER_MESSAGE`
/// different ones a message. Reacting twice is once.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/reactions", user: BoardUser, state: Extension<AppState>)]
pub async fn add_channel_reaction(board: Uuid, channel: Uuid, message: Uuid, emoji: String) -> Result<(), HttpError> {
    user.require_verified()?;
    let emoji = Reaction::clean(&emoji).map_err(bad_request)?;
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::react(&state.db, channel, message, user.0.id, &emoji)
        .await
        .found_or("no such message")?
        .or_bad_request(Reaction::too_many())
}

/// Pins a message (or a reply in a thread) to the channel, or with
/// `pinned` false, takes it off. Anyone who sees the channel may.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/pin", user: BoardUser, state: Extension<AppState>)]
pub async fn pin_channel_message(board: Uuid, channel: Uuid, message: Uuid, pinned: bool) -> Result<(), HttpError> {
    user.require_verified()?;
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    match db::channels::pin(&state.db, channel, message, user.0.id, pinned).await.or_internal()? {
        db::channels::Pinned::Done => Ok(()),
        db::channels::Pinned::Missing => false.or_not_found("no such message"),
        db::channels::Pinned::Full => Err(bad_request(too_many_pins())),
    }
}

/// The channel's pinned messages, the last pinned first.
#[get("/api/boards/{board}/channels/{channel}/pins", user: BoardUser, state: Extension<AppState>)]
pub async fn list_pinned_messages(board: Uuid, channel: Uuid) -> Result<Vec<ChannelMessage>, HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::pinned(&state.db, channel).await.or_internal()
}

/// Takes your `emoji` reaction off a message, if it's on it.
#[post("/api/boards/{board}/channels/{channel}/messages/{message}/reactions/remove", user: BoardUser, state: Extension<AppState>)]
pub async fn remove_channel_reaction(
    board: Uuid,
    channel: Uuid,
    message: Uuid,
    emoji: String,
) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::channels::unreact(&state.db, channel, message, user.0.id, emoji.trim()).await.or_internal()
}

/// How much of the board's chat reaches you when you're not looking: in
/// your inbox, and on your devices. Its channels follow it unless set
/// apart (`set_channel_notify`).
#[post("/api/boards/{board}/notify", user: BoardUser, state: Extension<AppState>)]
pub async fn set_board_notify(board: Uuid, level: NotifyLevel) -> Result<(), HttpError> {
    ensure_member(&state, board, user.0.id).await?;
    db::notify::set_board(&state.db, board, user.0.id, level).await.or_internal()
}

/// How much of a text channel or chat reaches you, set apart from its
/// board; `None` has it follow the board again.
#[post("/api/boards/{board}/channels/{channel}/notify", user: BoardUser, state: Extension<AppState>)]
pub async fn set_channel_notify(board: Uuid, channel: Uuid, level: Option<NotifyLevel>) -> Result<(), HttpError> {
    ensure_text_channel(&state, board, channel, user.0.id).await?;
    db::notify::set_channel(&state.db, board, channel, user.0.id, level).await.found_or("no such channel")
}

/// Puts you in a voice channel, and out of any other you're in.
#[post("/api/boards/{board}/channels/{channel}/voice/join", user: CurrentUser, state: Extension<AppState>)]
pub async fn join_voice(board: Uuid, channel: Uuid) -> Result<(), HttpError> {
    user.require_verified()?;
    ensure_member(&state, board, user.0.id).await?;
    let found = db::channels::find(&state.db, board, channel).await.found_or("no such channel")?;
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
    let found = db::channels::find(&state.db, board, channel).await.found_or("no such channel")?;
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

/// 404 unless `channel` is a text channel on `board` that `user` sees; 403
/// unless they're on the board.
#[cfg(feature = "server")]
async fn ensure_text_channel(state: &AppState, board: Uuid, channel: Uuid, user: Uuid) -> Result<(), HttpError> {
    let found = ensure_on(state, board, channel, user).await?;
    (found.kind == ChannelKind::Text).or_bad_request("that's a voice channel")?;
    Ok(())
}

/// The channel, if it's on `board` and `user` sees it (the whole board's,
/// or one they're on): 404 otherwise, as if it weren't there; 403 unless
/// they're on the board.
#[cfg(feature = "server")]
async fn ensure_on(state: &AppState, board: Uuid, channel: Uuid, user: Uuid) -> Result<Channel, HttpError> {
    ensure_member(state, board, user).await?;
    let found = db::channels::find(&state.db, board, channel).await.found_or("no such channel")?;
    let seen = found.members.as_ref().is_none_or(|members| members.contains(&user));
    seen.or_not_found("no such channel")?;
    Ok(found)
}
