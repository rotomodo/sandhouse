//! Boards: where a project's people work together. For now, a name, an
//! owner and members. People ask to join (usually from a post about the
//! board) and the owner lets them in.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub user: PublicUser,
    pub requested_at: DateTime<Utc>,
}

pub const MAX_NAME: usize = 120;

/// A name for a board made along with a post: the post's title, which fits
/// already (titles are shorter), trimmed.
pub fn name_from_title(title: &str) -> String {
    title.trim().chars().take(MAX_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit() {
        assert_eq!(name_from_title("  Co-op puzzle game "), "Co-op puzzle game");
        assert_eq!(name_from_title(&"x".repeat(200)).chars().count(), MAX_NAME);
    }

    #[test]
    fn owners_are_members() {
        assert!(Membership::Owner.is_member());
        assert!(!Membership::Requested.is_member());
    }
}
