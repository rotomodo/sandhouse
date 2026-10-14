//! Boards: where a project's people work together. A name, an owner and
//! members; anyone can start one, and people ask to join (usually from a
//! post the owner linked it to) and the owner lets them in. Inside, members
//! get channels (`channel`), work items (`work_item`) and pages (`page`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    channel::{Channel, VoiceMember},
    page::PageSummary,
    user::PublicUser,
};

/// Where the person asking stands with a board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Membership {
    /// Not on it, or signed out.
    #[default]
    None,
    /// Asked to join; waiting on the owner. Stays this way if the owner
    /// declines, so it reads the same to the person who asked.
    Requested,
    Member,
    Owner,
}

impl Membership {
    pub fn is_member(self) -> bool {
        matches!(self, Membership::Member | Membership::Owner)
    }
}

/// What a post shows of its board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardSummary {
    pub id: Uuid,
    pub name: String,
    pub member_count: i64,
    /// The viewer's.
    pub membership: Membership,
    /// Requests waiting on the owner; 0 for anyone else.
    pub pending_count: i64,
}

/// A board's page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub id: Uuid,
    pub name: String,
    pub owner: PublicUser,
    /// The owner first, then by when they joined.
    pub members: Vec<PublicUser>,
    /// People waiting to be let in, oldest first. Only the owner sees them;
    /// empty for anyone else.
    pub requests: Vec<JoinRequest>,
    pub membership: Membership,
    pub created_at: DateTime<Utc>,
}

/// The boards you're on, for the Boards side of the app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MyBoards {
    /// In the order you joined them (yours from when you made them), so
    /// they stay put in the rail as you move between them.
    pub boards: Vec<BoardSummary>,
    /// The one you were in last, where the Boards switch takes you; the
    /// newest joined if you haven't opened any.
    pub last_visited: Option<Uuid>,
}

impl MyBoards {
    /// Join requests waiting on you, across the boards you own.
    pub fn pending_count(&self) -> i64 {
        self.boards.iter().map(|board| board.pending_count).sum()
    }
}

/// What a member sees down the side of a board: its channels, who's in its
/// voice channels and its page tree. Fetched again every so often, for who's
/// in voice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardNav {
    /// Text and voice together, oldest first.
    pub channels: Vec<Channel>,
    /// Everyone in one of the board's voice channels, by when they joined.
    pub voice: Vec<VoiceMember>,
    /// Every page, parents and children mixed, oldest first; `parent_id`
    /// makes the tree.
    pub pages: Vec<PageSummary>,
    /// Members with the board open lately, the one asking included, in the
    /// order they joined it.
    pub active: Vec<PublicUser>,
}

/// How long, in seconds, a member counts as active after their browser last
/// fetched the board's side panel. It refetches well inside this (see
/// `NAV_POLL_MS` in `ui::pages::board`).
pub const ACTIVE_TIMEOUT_SECS: i64 = 30;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub user: PublicUser,
    pub requested_at: DateTime<Utc>,
}

pub const MAX_NAME: usize = 120;

/// Checks a new board's name, already trimmed. The browser and the server
/// both run it.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("give the board a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("names are at most {MAX_NAME} characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_need_something_and_must_fit() {
        assert!(validate_name("Co-op puzzle game").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name(&"x".repeat(MAX_NAME)).is_ok());
        assert!(validate_name(&"x".repeat(MAX_NAME + 1)).is_err());
    }

    #[test]
    fn owners_are_members() {
        assert!(Membership::Owner.is_member());
        assert!(!Membership::Requested.is_member());
    }
}
