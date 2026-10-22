//! Boards: where a project's people work together. A name, an owner and
//! members; anyone can start one, and people ask to join (usually from a
//! post the owner linked it to) and the owner or an admin lets them in.
//! Inside, members get channels (`channel`) and the project spaces they add
//! (`space`): pages, todo boards, wikis and study decks. What each member
//! may do there is their role's permissions (`permission`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    channel::{Channel, VoiceMember},
    page::PageSummary,
    space::Space,
    user::PublicUser,
};

pub use super::permission::{Access, BuiltinRole, CustomRole, CustomRoleInput, Permission, Permissions, Role, RoleRef};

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

/// A member, for the settings page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardMember {
    pub user: PublicUser,
    pub access: Access,
    pub joined_at: DateTime<Utc>,
}

/// What the board's settings page shows: who's on it in what role, the
/// roles and what each allows, and what people who join start as.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardSettings {
    /// The owner first, then by when they joined.
    pub members: Vec<BoardMember>,
    pub default_role: RoleRef,
    /// Every built-in role, least to most, as the board has it.
    pub builtin_roles: Vec<BuiltinRole>,
    /// The board's own roles, by name.
    pub custom_roles: Vec<CustomRole>,
    /// Whether the overview shows the "Coming up" card of meetings.
    pub show_meetings: bool,
}

/// What a post shows of its board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardSummary {
    pub id: Uuid,
    pub name: String,
    pub member_count: i64,
    /// The viewer's.
    pub membership: Membership,
    /// Requests waiting on the owner (or, in your own list of boards, on
    /// you as its owner or an admin); 0 for anyone else.
    pub pending_count: i64,
    /// Whether you let people in and invite them (`Permission::Invite`).
    /// Only filled in for your own list of boards (`db::boards::mine`).
    #[serde(default)]
    pub manages: bool,
}

/// A board's page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub id: Uuid,
    pub name: String,
    pub owner: PublicUser,
    /// The owner first, then by when they joined.
    pub members: Vec<PublicUser>,
    /// People waiting to be let in, oldest first. Only the owner and admins
    /// see them; empty for anyone else.
    pub requests: Vec<JoinRequest>,
    pub membership: Membership,
    /// The viewer's role and what it allows; `None` unless they're on it.
    pub access: Option<Access>,
    /// Whether the overview shows the next few meetings; off unless the
    /// owner or an admin turns it on.
    #[serde(default)]
    pub show_meetings: bool,
    pub created_at: DateTime<Utc>,
}

impl Board {
    /// Whether the viewer may do `permission`; never when they aren't on
    /// it.
    pub fn can(&self, permission: Permission) -> bool {
        self.access.as_ref().is_some_and(|access| access.can(permission))
    }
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
    /// Join requests waiting on you, across the boards you manage.
    pub fn pending_count(&self) -> i64 {
        self.boards.iter().map(|board| board.pending_count).sum()
    }
}

/// What a member sees down the side of a board: its channels, who's in its
/// voice channels, its spaces and their page trees. Fetched again every so
/// often, for who's in voice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardNav {
    /// Text and voice together, oldest first.
    pub channels: Vec<Channel>,
    /// Everyone in one of the board's voice channels, by when they joined.
    pub voice: Vec<VoiceMember>,
    /// The board's spaces, but those in the trash, in their order.
    pub spaces: Vec<Space>,
    /// Every page in those spaces (pages, wikis and study notes), parents
    /// and children mixed, each page's children in their order;
    /// `space_id` says whose, and `parent_id` makes the trees.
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
