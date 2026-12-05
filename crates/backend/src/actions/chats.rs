//! Chatting, wherever it happens: a board's text channels and chats, and
//! direct chats between two people on no board (`db::direct`). One set of
//! actions for both; `Actor::chat` says who may.
//!
//! In a board, that's whoever sees the channel (the whole board, or a
//! members-only one's members). In a direct chat, its two people, except
//! while it's a message request (`db::direct::Standing::is_request`): then
//! either may read, the sender may edit or take back their one message,
//! and the other may reply, which accepts it; nothing else (reactions,
//! pins, files, threads, typing) until it's accepted. Blocking either way
//! stops everything but reading and one's own messages.
//!
//! Each action takes `on`, the board the caller says the channel is on (a
//! board's URLs have it), or `None` to go by the channel alone: a channel
//! on another board, or a direct chat asked for on a board, is as if it
//! weren't there.

use std::{borrow::Cow, collections::HashSet};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Via, invalid};
use crate::db::{self, direct::Standing};
use models::{
    channel::{Channel, ChannelKind, ChannelMessage, ChannelThread, ChatOpen, ChatSearch, Reaction, too_many_pins},
    notify::NotifyLevel,
    space::clean_emoji,
};

/// Messages per page of `messages`.
pub const PAGE_SIZE: i64 = 50;

/// What an action does in a chat, for `Actor::chat`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChatNeed {
    /// Look: its messages, pins, threads, who's typing.
    Read,
    /// Write a message in it (not a reply in a thread).
    Send,
    /// Anything more: react, pin, attach a file, reply in a thread, say
    /// you're typing.
    Act,
    /// Change or take back one's own message or upload.
    Own,
}

/// A chat someone may use, as `Actor::chat` found it.
#[derive(Clone, Debug)]
pub struct Chat {
    pub channel: Channel,
    /// For a direct chat, where it stands for them.
    pub direct: Option<Standing>,
}

impl Chat {
    /// Messages are only in text channels.
    pub fn text(self) -> ActionResult<Self> {
        if self.channel.kind == ChannelKind::Text {
            Ok(self)
        } else {
            Err(invalid("that's a voice channel".to_owned()))
        }
    }
}

impl Actor<'_> {
    /// `channel`, if they may `need` there: see the module docs. 404 for a
    /// channel they don't see (or that isn't on `on`), 403 for one on a
    /// board they're not on (as `reach` says), or for what a message
    /// request or a block doesn't allow.
    pub async fn chat(&self, on: Option<Uuid>, channel: Uuid, need: ChatNeed) -> ActionResult<Chat> {
        if let Some(board) = on {
            self.reach(board).await?;
        }
        let missing = || ActionError::NotFound("no such channel".into());
        let found = db::channels::find_any(&self.state.db, channel).await?.ok_or_else(missing)?;
        match found.board_id {
            Some(board) => {
                if on.is_some_and(|on| on != board) {
                    return Err(missing());
                }
                self.reach(board).await?;
                let seen = found.members.as_ref().is_none_or(|members| members.contains(&self.user));
                if !seen {
                    return Err(missing());
                }
                Ok(Chat { channel: found, direct: None })
            }
            None => {
                // Tokens are for a board; a direct chat is on none.
                if on.is_some() || matches!(self.via, Via::Mcp(_)) {
                    return Err(missing());
                }
                let standing = db::direct::standing(&self.state.db, channel, self.user)
                    .await?
                    .found("no such conversation".into())?;
                direct_allows(&standing, need)?;
                Ok(Chat { channel: found, direct: Some(standing) })
            }
        }
    }
}

/// Whether a direct chat standing as `standing` for them allows `need`.
fn direct_allows(standing: &Standing, need: ChatNeed) -> ActionResult<()> {
    let refuse = |message: &'static str| Err(ActionError::Forbidden(Cow::Borrowed(message)));
    match need {
        ChatNeed::Read | ChatNeed::Own => Ok(()),
        _ if standing.blocked => refuse("you can't message this person"),
        ChatNeed::Send if standing.request_pending() => refuse("your message request hasn't been accepted yet"),
        ChatNeed::Send => Ok(()),
        ChatNeed::Act if !standing.is_request() => Ok(()),
        ChatNeed::Act if standing.accepted => refuse("you can do that once they accept your message request"),
        ChatNeed::Act => refuse("accept the message request first"),
    }
}

/// Up to `PAGE_SIZE` of its messages, newest first, from before `before`
/// (a message's `created_at` and id) if given. The newest page is what's on
/// screen, so it marks the chat read.
pub async fn messages(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    before: Option<(DateTime<Utc>, Uuid)>,
) -> ActionResult<Vec<ChannelMessage>> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    let db = &actor.state.db;
    if before.is_none() {
        db::channels::mark_read(db, channel, actor.user).await?;
    }
    Ok(db::channels::messages(db, channel, before, PAGE_SIZE).await?)
}

/// The chat as it opens (`ChatOpen`), after one access check: when they'd
/// last read it, its newest page (`messages`'), and with `thread`, that
/// thread (`thread`'s), in two rounds of queries at once rather than a
/// request each. With `mark`, the chat (and the thread) is read now; a
/// look ahead of opening it (hovering its link) leaves it unread.
pub async fn open(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    thread: Option<Uuid>,
    mark: bool,
) -> ActionResult<ChatOpen> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    let opened = db::channels::open(&actor.state.db, channel, actor.user, thread, mark, PAGE_SIZE).await?;
    Ok(ChatOpen {
        read_at: opened.read_at,
        messages: opened.messages,
        thread: opened.thread.map(|(root, replies)| ChannelThread { root, replies }),
    })
}

/// When they last read it, if ever, before opening it now: where its "New"
/// line goes. Ask before `messages`, which marks it read.
pub async fn read_at(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid) -> ActionResult<Option<DateTime<Utc>>> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    Ok(db::channels::read_at(&actor.state.db, channel, actor.user).await?)
}

/// Sends a message, or with `thread`, a reply under that message, with
/// `files` on it in that order: theirs, uploaded to this chat and not sent
/// yet. Its text may be empty when there are files.
pub async fn send(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    thread: Option<Uuid>,
    body: &str,
    files: &[Uuid],
) -> ActionResult<ChannelMessage> {
    actor.require_verified()?;
    let body = body.trim();
    let mut seen = HashSet::new();
    let files: Vec<Uuid> = files.iter().copied().filter(|file| seen.insert(*file)).collect();
    ChannelMessage::validate(body, files.len())?;
    let need = if thread.is_some() || !files.is_empty() { ChatNeed::Act } else { ChatNeed::Send };
    actor.chat(on, channel, need).await?.text()?;
    match db::channels::send_in(&actor.state.db, channel, thread, actor.user, body, &files).await? {
        Ok(sent) => Ok(sent),
        Err(db::channels::NotSent::Files) => Err(invalid("a file is gone or was already sent; attach it again".into())),
        Err(db::channels::NotSent::Thread) => Err(invalid("that message can't be replied to".into())),
    }
}

/// A thread: the message it's under and its replies. Opening it marks it
/// read, so its replies leave their inbox.
pub async fn thread(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, thread: Uuid) -> ActionResult<ChannelThread> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    let db = &actor.state.db;
    let (root, replies) = db::channels::thread(db, channel, thread).await?.found("no such thread".into())?;
    db::channels::mark_thread_read(db, thread, actor.user).await?;
    Ok(ChannelThread { root, replies })
}

/// Says they're typing, for `TYPING_SECS`.
pub async fn typing(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid) -> ActionResult<()> {
    actor.chat(on, channel, ChatNeed::Act).await?.text()?;
    Ok(db::channels::typing(&actor.state.db, channel, actor.user).await?)
}

/// Who else is typing, longest first.
pub async fn typing_now(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid) -> ActionResult<Vec<Uuid>> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    Ok(db::channels::typing_now(&actor.state.db, channel, actor.user).await?)
}

/// Takes back a file they uploaded here and haven't sent.
pub async fn discard_file(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, file: Uuid) -> ActionResult<()> {
    actor.chat(on, channel, ChatNeed::Own).await?.text()?;
    db::channel_files::discard(&actor.state.db, channel, file, actor.user)
        .await?
        .found("no such file waiting to be sent".into())
}

/// Changes the text of one of their messages; it shows as edited. Its text
/// may be empty only if it has files.
pub async fn edit(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, message: Uuid, body: &str) -> ActionResult<()> {
    actor.require_verified()?;
    let body = body.trim();
    if !body.is_empty() {
        ChannelMessage::validate_body(body)?;
    }
    actor.chat(on, channel, ChatNeed::Own).await?.text()?;
    db::channels::edit_message(&actor.state.db, channel, message, actor.user, body)
        .await?
        .found("no such message of yours, or it would be left empty".into())
}

/// Deletes one of their messages. In a direct chat, taking back the one
/// message of a request takes back the request.
pub async fn delete(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, message: Uuid) -> ActionResult<()> {
    actor.chat(on, channel, ChatNeed::Own).await?.text()?;
    db::channels::delete_message(&actor.state.db, channel, message, actor.user)
        .await?
        .found("no such message of yours".into())
}

/// Reacts to a message with `emoji` (one emoji: `space::clean_emoji`), or
/// again with one it has already: up to `Reaction::MAX_PER_MESSAGE`
/// different ones a message. Reacting twice is once.
pub async fn react(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, message: Uuid, emoji: &str) -> ActionResult<()> {
    actor.require_verified()?;
    let emoji = clean_emoji(emoji)?;
    actor.chat(on, channel, ChatNeed::Act).await?.text()?;
    let added = db::channels::react(&actor.state.db, channel, message, actor.user, &emoji)
        .await?
        .found("no such message".into())?;
    if added { Ok(()) } else { Err(Reaction::too_many().into()) }
}

/// Takes their `emoji` reaction off a message, if it's on it.
pub async fn unreact(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    message: Uuid,
    emoji: &str,
) -> ActionResult<()> {
    actor.chat(on, channel, ChatNeed::Own).await?.text()?;
    Ok(db::channels::unreact(&actor.state.db, channel, message, actor.user, emoji.trim()).await?)
}

/// Pins a message (or a reply in a thread), or with `pinned` false, takes
/// it off. Anyone who may act in the chat may.
pub async fn pin(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid, message: Uuid, pinned: bool) -> ActionResult<()> {
    actor.require_verified()?;
    actor.chat(on, channel, ChatNeed::Act).await?.text()?;
    match db::channels::pin(&actor.state.db, channel, message, actor.user, pinned).await? {
        db::channels::Pinned::Done => Ok(()),
        db::channels::Pinned::Missing => Err(ActionError::NotFound("no such message".into())),
        db::channels::Pinned::Full => Err(invalid(too_many_pins())),
    }
}

/// Its pinned messages, the last pinned first.
pub async fn pins(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid) -> ActionResult<Vec<ChannelMessage>> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    Ok(db::channels::pinned(&actor.state.db, channel).await?)
}

/// Its messages that match `text`, newest first (`db::channels::search`).
pub async fn search(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    text: &str,
) -> ActionResult<Vec<ChannelMessage>> {
    let text = ChatSearch::text(text)?;
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    Ok(db::channels::search(&actor.state.db, channel, &text, ChatSearch::LIMIT).await?)
}

/// How much of it reaches them when they're not looking, set apart from
/// its board; `None` has it follow the board again (a direct chat: back to
/// everything).
pub async fn set_notify(
    actor: &Actor<'_>,
    on: Option<Uuid>,
    channel: Uuid,
    level: Option<NotifyLevel>,
) -> ActionResult<()> {
    let chat = actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    db::notify::set_channel(&actor.state.db, chat.channel.board_id, channel, actor.user, level)
        .await?
        .found("no such channel".into())
}

/// Marks it read up to now, for the unread counts.
pub async fn mark_read(actor: &Actor<'_>, on: Option<Uuid>, channel: Uuid) -> ActionResult<()> {
    actor.chat(on, channel, ChatNeed::Read).await?.text()?;
    Ok(db::channels::mark_read(&actor.state.db, channel, actor.user).await?)
}

/// Messages `to`, opening a direct chat with them if there isn't one, and
/// returns the chat's id. From someone who isn't their friend, it's a
/// message request.
pub async fn start_direct(actor: &Actor<'_>, to: Uuid, body: &str) -> ActionResult<(Uuid, ChannelMessage)> {
    actor.require_verified()?;
    let body = body.trim();
    ChannelMessage::validate(body, 0)?;
    if to == actor.user {
        return Err(invalid("that's you".into()));
    }
    let db = &actor.state.db;
    db::users::find_by_id(db, to).await?.found("no such user".into())?;
    if db::blocks::between(db, actor.user, to).await? {
        return Err(ActionError::Forbidden("you can't interact with this person".into()));
    }
    let chat = db::direct::open(db, actor.user, to).await?;
    let sent = send(actor, None, chat, None, body, &[]).await?;
    Ok((chat, sent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(friends: bool, accepted: bool, other_accepted: bool, sent: bool) -> Standing {
        Standing { other: Uuid::nil(), friends, accepted, other_accepted, blocked: false, sent }
    }

    fn allowed(standing: Standing, need: ChatNeed) -> bool {
        direct_allows(&standing, need).is_ok()
    }

    #[test]
    fn a_request_lets_its_sender_write_once_and_change_it() {
        // Sent, not accepted yet.
        let sender = standing(false, true, false, true);
        assert!(allowed(sender, ChatNeed::Read));
        assert!(allowed(sender, ChatNeed::Own));
        assert!(!allowed(sender, ChatNeed::Send));
        assert!(!allowed(sender, ChatNeed::Act));
        // Took it back: may write again.
        assert!(allowed(standing(false, true, false, false), ChatNeed::Send));
    }

    #[test]
    fn a_request_lets_its_receiver_reply_and_nothing_more() {
        let receiver = standing(false, false, true, false);
        assert!(allowed(receiver, ChatNeed::Read));
        assert!(allowed(receiver, ChatNeed::Send));
        assert!(!allowed(receiver, ChatNeed::Act));
    }

    #[test]
    fn accepted_or_friends_may_do_anything() {
        for chat in
            [standing(false, true, true, true), standing(true, true, false, true), standing(true, false, false, false)]
        {
            for need in [ChatNeed::Read, ChatNeed::Send, ChatNeed::Act, ChatNeed::Own] {
                assert!(allowed(chat, need), "{chat:?} {need:?}");
            }
        }
    }

    #[test]
    fn a_block_stops_all_but_reading_and_ones_own() {
        let blocked = Standing { blocked: true, ..standing(true, true, true, true) };
        assert!(allowed(blocked, ChatNeed::Read));
        assert!(allowed(blocked, ChatNeed::Own));
        assert!(!allowed(blocked, ChatNeed::Send));
        assert!(!allowed(blocked, ChatNeed::Act));
    }
}
