//! Direct messages between two people.
//!
//! A conversation is a direct chat: a chat channel on no board (see
//! `channel`), so its messages are `ChannelMessage`s with all they can do.
//! What's here is only what's its own: who it's with and the message
//! request. (`Message` is a direct chat's message as apps from before
//! direct chats were channels read it.)
//!
//! Anyone signed in can message anyone. A conversation sits in one of two
//! folders for each member: Messages, or Requests while it's from someone who
//! isn't their friend and they haven't accepted it yet. Whoever sent a
//! request can't send more until it's accepted.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use uuid::Uuid;

use super::{channel::Channel, post::check_len, user::PublicUser};

/// One row of the inbox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: Uuid,
    /// The other person.
    pub with: PublicUser,
    /// The post it started from, if any and if it still exists.
    pub post_id: Option<Uuid>,
    pub last_message: Option<Message>,
    pub last_message_at: DateTime<Utc>,
    /// Messages from the other person since this user last read it.
    pub unread_count: i64,
    /// Where it shows for this user.
    pub folder: Folder,
    /// Whether the two are friends.
    pub friends: bool,
    /// This user sent a message request the other hasn't accepted, so they
    /// can't send another yet.
    pub request_pending: bool,
}

impl ConversationSummary {
    /// Whether this user can send a message now.
    pub fn can_send(&self) -> bool {
        !self.request_pending
    }

    /// Whether it's still a message request, one way or the other: to this
    /// user, or theirs waiting. Until it's accepted they can only write
    /// (and edit or delete what they wrote): no reactions, pins, files or
    /// threads.
    pub fn is_request(&self) -> bool {
        self.folder == Folder::Requests || self.request_pending
    }
}

/// A direct chat, opened: the chat, and where it stands for you.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectChat {
    pub channel: Channel,
    pub summary: ConversationSummary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Folder {
    /// Friends, and conversations this user started or accepted.
    Messages,
    /// From people who aren't their friends, until accepted.
    Requests,
}

/// What the top bar's dots are for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxCounts {
    /// Conversations in Messages with something unread.
    pub unread: i64,
    /// Message requests waiting for an answer.
    pub requests: i64,
    /// Friend requests waiting for an answer.
    pub friend_requests: i64,
    /// For the inbox's dot: unread notices and busy channels
    /// (`inbox::InboxFeed::waiting`).
    pub inbox: i64,
}

impl InboxCounts {
    /// For the Messages dot: anything waiting from someone writing to you.
    pub fn messages(&self) -> i64 {
        self.unread + self.requests + self.friend_requests
    }
}

/// A message in a direct chat, for apps from before direct chats were
/// channels (`api::conversations`): its text alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub sender_id: Uuid,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

impl Message {
    pub const MAX_BODY: usize = 4000;

    pub fn validate_body(body: &str) -> Result<(), String> {
        check_len(body, Self::MAX_BODY, "message")?;
        check_text(body, "message")
    }
}
