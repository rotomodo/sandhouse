//! The inbox: what happened on your boards (someone asked to join, joined,
//! invited you, added a work item or scheduled a meeting; a meeting about
//! to start; a channel with messages you haven't read), as opposed to
//! Messages, which is people writing to you. See `migrations/*_inbox.sql`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{slug::slug_enum, user::PublicUser};

slug_enum! {
    /// What a notice is about. The slugs are the `notifications.kind` values.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum NoticeKind {
        /// `actor` joined a board of yours (accepting an invite).
        MemberJoined = "member_joined",
        /// `actor` asked to join a board of yours.
        JoinRequest = "join_request",
        /// `actor` invited you onto their board.
        BoardInvite = "board_invite",
        /// `actor` added a work item on a board you're on.
        WorkItem = "work_item",
        /// `actor` scheduled a meeting on a board you're on.
        Meeting = "meeting",
        /// A meeting on a board you're on starts soon (no actor).
        MeetingSoon = "meeting_soon",
        /// `actor` commented on a work item you're on, or @mentioned you in
        /// a comment. Only ever in `InboxFeed::comments`: apps from before
        /// it can't read it in `notices`.
        WorkItemComment = "work_item_comment",
    }
}

/// One thing in the inbox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: Uuid,
    pub kind: NoticeKind,
    pub board_id: Uuid,
    pub board_name: String,
    /// Who did it; `None` if they've since deleted their account.
    pub actor: Option<PublicUser>,
    /// For `WorkItem`: its number and title.
    pub work_item: Option<(i32, String)>,
    /// For `Meeting` and `MeetingSoon`.
    #[serde(default)]
    pub meeting: Option<MeetingNotice>,
    /// For `WorkItemComment`: what the comment says.
    #[serde(default)]
    pub comment: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Seen in an inbox opened before.
    pub read: bool,
    /// For a join request or an invite: still waiting on you, so it shows
    /// Accept and Decline.
    pub pending: bool,
}

/// The meeting a notice is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingNotice {
    pub title: String,
    /// Which occurrence: for a new meeting, its first.
    pub occurs_at: DateTime<Utc>,
    /// Its voice channel, if it has one.
    pub channel_id: Option<Uuid>,
}

/// A text channel or chat with messages you haven't read, where you hear
/// about every message (`notify::NotifyLevel::All`, the default).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusyChannel {
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    pub channel_name: String,
    pub unread: i64,
    pub latest_at: DateTime<Utc>,
}

/// Someone @mentioned you in a text channel or chat, or replied in a thread
/// you're in, lately (the last `MENTION_DAYS`), where you hear more than
/// nothing (`notify`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mention {
    pub message_id: Uuid,
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    /// Empty for a chat without a name.
    pub channel_name: String,
    pub is_chat: bool,
    pub author: PublicUser,
    /// The message, as written.
    pub body: String,
    pub created_at: DateTime<Utc>,
    /// You've read the channel since (for one in a thread, the thread).
    pub read: bool,
    /// In a thread: the message it's under.
    #[serde(default)]
    pub thread_id: Option<Uuid>,
    /// A reply in a thread you're in, rather than a mention.
    #[serde(default)]
    pub reply: bool,
}

/// How long a mention stays in the inbox, in days.
pub const MENTION_DAYS: i32 = 14;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxFeed {
    /// Newest first.
    pub notices: Vec<Notice>,
    /// Most unread first.
    pub channels: Vec<BusyChannel>,
    /// Newest first.
    #[serde(default)]
    pub mentions: Vec<Mention>,
    /// Notices of comments on work items (`NoticeKind::WorkItemComment`),
    /// newest first. Kept apart from `notices` for apps from before them.
    #[serde(default)]
    pub comments: Vec<Notice>,
}

impl InboxFeed {
    /// What the top bar's dot is for: unread notices, channels with unread
    /// messages, and unread mentions in channels besides those.
    pub fn waiting(&self) -> i64 {
        let notices = self.notices.iter().chain(&self.comments).filter(|notice| !notice.read).count();
        // Outside a thread, one in a channel with unread messages is
        // counted with the channel.
        let counted = |mention: &Mention| {
            mention.thread_id.is_none() && self.channels.iter().any(|busy| busy.channel_id == mention.channel_id)
        };
        let mentions = self.mentions.iter().filter(|mention| !mention.read && !counted(mention)).count();
        (notices + self.channels.len() + mentions) as i64
    }
}

/// What came of inviting someone onto your board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Invited {
    /// They'll find it in their inbox.
    Sent,
    /// They'd been invited already.
    AlreadyInvited,
    /// They'd asked to join, so they're in now.
    Joined,
    /// They're on it already.
    AlreadyMember,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn kinds_round_trip_through_their_slugs() {
        round_trips::<NoticeKind>();
        serde_is_slug::<NoticeKind>();
        serializes_as(NoticeKind::MemberJoined, "\"member_joined\"");
    }
}
