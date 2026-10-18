//! The inbox: what happened on your boards (someone asked to join, joined,
//! invited you, added a work item or scheduled a meeting; a meeting about
//! to start; a channel piling up), as opposed to
//! Messages, which is people writing to you. See `migrations/*_inbox.sql`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;

/// A channel shows in the inbox with more than this many unread.
pub const BUSY_CHANNEL: i64 = 10;

/// What a notice is about. The slugs are the `notifications.kind` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// `actor` joined a board of yours (accepting an invite).
    MemberJoined,
    /// `actor` asked to join a board of yours.
    JoinRequest,
    /// `actor` invited you onto their board.
    BoardInvite,
    /// `actor` added a work item on a board you're on.
    WorkItem,
    /// `actor` scheduled a meeting on a board you're on.
    Meeting,
    /// A meeting on a board you're on starts soon (no actor).
    MeetingSoon,
}

impl NoticeKind {
    pub const ALL: [NoticeKind; 6] =
        [Self::MemberJoined, Self::JoinRequest, Self::BoardInvite, Self::WorkItem, Self::Meeting, Self::MeetingSoon];

    pub fn slug(self) -> &'static str {
        match self {
            Self::MemberJoined => "member_joined",
            Self::JoinRequest => "join_request",
            Self::BoardInvite => "board_invite",
            Self::WorkItem => "work_item",
            Self::Meeting => "meeting",
            Self::MeetingSoon => "meeting_soon",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter()
            .find(|kind| kind.slug() == slug)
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

/// A text channel with more than `BUSY_CHANNEL` messages you haven't read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusyChannel {
    pub board_id: Uuid,
    pub board_name: String,
    pub channel_id: Uuid,
    pub channel_name: String,
    pub unread: i64,
    pub latest_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxFeed {
    /// Newest first.
    pub notices: Vec<Notice>,
    /// Most unread first.
    pub channels: Vec<BusyChannel>,
}

impl InboxFeed {
    /// What the top bar's dot is for: unread notices and busy channels.
    pub fn waiting(&self) -> i64 {
        self.notices.iter().filter(|notice| !notice.read).count() as i64 + self.channels.len() as i64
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

    #[test]
    fn kinds_round_trip_through_their_slugs() {
        for kind in NoticeKind::ALL {
            assert_eq!(NoticeKind::from_slug(kind.slug()), Some(kind));
        }
        assert_eq!(NoticeKind::from_slug("nope"), None);
    }
}
