//! Boards: where a project's people work together. A name, an owner and
//! members; anyone can start one, and people ask to join (usually from a
//! post the owner linked it to) and the owner or an admin lets them in.
//! Inside, members get channels (`channel`) and the project spaces they add
//! (`space`): pages, todo boards, wikis and study decks. What each member
//! may do there is their role's permissions (`permission`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::Invalid;
use uuid::Uuid;

use super::{
    channel::{Channel, VoiceMember},
    notify::NotifySettings,
    slug::slug_enum,
    space::{Space, SpaceKind},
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

slug_enum! {
    #![from_slug_or_default]
    /// The accent color inside a board: buttons, links, what's selected. The
    /// slug is what the database stores, and the board's `data-board-theme`
    /// (see board_themes.css).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum BoardTheme {
        /// The site's own blue.
        #[default]
        Default = "default" { label: "Sky" },
        Forest = "forest" { label: "Forest" },
        Sunset = "sunset" { label: "Sunset" },
        Berry = "berry" { label: "Berry" },
        Grape = "grape" { label: "Grape" },
        Ember = "ember" { label: "Ember" },
        Slate = "slate" { label: "Slate" },
    }
}

slug_enum! {
    #![from_slug_or_default]
    /// What's behind a board's panes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum BoardBackground {
        #[default]
        None = "none" { label: "Plain" },
        Dots = "dots" { label: "Dots" },
        Grid = "grid" { label: "Grid" },
        Dawn = "dawn" { label: "Dawn" },
        Dusk = "dusk" { label: "Dusk" },
        Meadow = "meadow" { label: "Meadow" },
        /// The board's background picture (`BoardImageKind::Background`).
        Image = "image" { label: "Picture" },
    }
}

impl BoardBackground {
    /// The ones to pick from; `Image` comes from uploading a picture.
    pub const PRESETS: [BoardBackground; 6] = [
        BoardBackground::None,
        BoardBackground::Dots,
        BoardBackground::Grid,
        BoardBackground::Dawn,
        BoardBackground::Dusk,
        BoardBackground::Meadow,
    ];
}

slug_enum! {
    /// A board's pictures.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum BoardImageKind {
        /// Its square, in place of the initials.
        Icon = "icon",
        /// Behind its panes.
        Background = "background",
    }
}

impl BoardImageKind {
    /// Where it's served; `version` (when it was uploaded) changes with
    /// each new one, so the URL can be cached for good.
    pub fn url(self, board: Uuid, version: i64) -> String {
        format!("/api/board-images/{board}/{}?v={version}", self.slug())
    }
}

/// How many tile colors there are (`--tile-0` to `--tile-5`).
pub const TILE_COLORS: i16 = 6;

/// The color a board's tile uses: the one picked, or one by its id.
pub fn tile_color(id: Uuid, picked: Option<i16>) -> i16 {
    picked.filter(|color| (0..TILE_COLORS).contains(color)).unwrap_or((id.as_u128() % TILE_COLORS as u128) as i16)
}

/// How a board looks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardLook {
    /// Its picture, in place of the initials.
    pub image_url: Option<String>,
    /// The tile color picked; `None` picks one by its id.
    pub color: Option<i16>,
    pub theme: BoardTheme,
    pub background: BoardBackground,
    /// The background picture, if one was uploaded (whether or not it's
    /// the background in use).
    pub background_url: Option<String>,
}

pub const MAX_DESCRIPTION: usize = 500;

/// Checks a board's description, already trimmed.
pub fn validate_description(description: &str) -> Result<(), Invalid> {
    if description.chars().count() > MAX_DESCRIPTION {
        return Err(Invalid(format!("descriptions are at most {MAX_DESCRIPTION} characters")));
    }
    check_text(description, "description")
}

slug_enum! {
    #![from_slug_or_default]
    /// Who can see a board from outside it.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Visibility {
        /// Anyone can see its overview, and posts can link it.
        #[default]
        Public = "public" {
            label: "Public",
            description: "Anyone can see the board's name, description and members, and you can post about it on Discover. What's inside stays for members.",
        },
        /// Only its members and people invited onto it.
        Private = "private" {
            label: "Private",
            description: "Only members and people you invite know it's there. Nobody can ask to join, and it can't be posted about.",
        },
    }
}

slug_enum! {
    #![from_slug_or_default]
    /// How people get onto a board.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum JoinPolicy {
        /// Anyone signed in joins at once, in the default role.
        Open = "open" {
            label: "Anyone can join",
            description: "Whoever wants to join is in straight away, in the role people who join start with.",
        },
        /// They ask, and someone who lets people in answers.
        #[default]
        Request = "request" {
            label: "People ask to join",
            description: "People ask, and someone whose role lets people in says yes or no.",
        },
        /// Only people invited.
        Invite = "invite" {
            label: "Invite only",
            description: "Only people a member with that permission invites can join.",
        },
    }
}

impl JoinPolicy {
    /// How it works for a board that's `visibility`: a private board takes
    /// invites only, whatever it says.
    pub fn effective(self, visibility: Visibility) -> JoinPolicy {
        match visibility {
            Visibility::Private => JoinPolicy::Invite,
            Visibility::Public => self,
        }
    }
}

/// A post about the board, for its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardPost {
    pub id: Uuid,
    pub title: String,
    pub author: PublicUser,
    /// Open posts are on Discover; closed ones are only on their page and
    /// their author's profile.
    pub open: bool,
    /// Whether the one asking wrote it (and so may close or reopen it).
    pub mine: bool,
    pub created_at: DateTime<Utc>,
}

/// A member, for the settings page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardMember {
    pub user: PublicUser,
    pub access: Access,
    pub joined_at: DateTime<Utc>,
}

/// How the overview's members list is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberOrder {
    /// The owner, then whoever's role allows most, then by name.
    #[default]
    Role,
    /// Whoever joined last first.
    Recent,
}

/// Members per page of the overview's list.
pub const MEMBERS_PAGE: i64 = 50;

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
    pub name: String,
    pub description: String,
    pub look: BoardLook,
    pub visibility: Visibility,
    pub join_policy: JoinPolicy,
    /// Whether meetings are on: the side panel's Meetings link and the
    /// overview's "Coming up" card. Off for new boards.
    pub show_meetings: bool,
    /// Whether MCP clients may work in the board (off until turned on).
    pub mcp_enabled: bool,
}

/// What a post shows of its board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardSummary {
    pub id: Uuid,
    pub name: String,
    /// Its picture, if it has one, and its tile color, if one was picked.
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub color: Option<i16>,
    /// How people get on it, private boards counting as invite only.
    #[serde(default)]
    pub join_policy: JoinPolicy,
    pub member_count: i64,
    /// The viewer's.
    pub membership: Membership,
    /// Requests waiting on the owner (or, in your own list of boards, on
    /// you as its owner or an admin); 0 for anyone else.
    pub pending_count: i64,
    /// Whether you may post about it on Discover: your role allows it
    /// (`Permission::Post`) and the board is public. Only filled in for your
    /// own list of boards.
    #[serde(default)]
    pub can_post: bool,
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
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub look: BoardLook,
    #[serde(default)]
    pub visibility: Visibility,
    /// As set; see `JoinPolicy::effective` for how it works.
    #[serde(default)]
    pub join_policy: JoinPolicy,
    pub owner: PublicUser,
    /// The owner first, then by when they joined.
    pub members: Vec<PublicUser>,
    /// People waiting to be let in, oldest first. Only the owner and admins
    /// see them; empty for anyone else.
    pub requests: Vec<JoinRequest>,
    pub membership: Membership,
    /// The viewer's role and what it allows; `None` unless they're on it.
    pub access: Option<Access>,
    /// Whether meetings are on: the side panel's Meetings link and the
    /// overview's next few meetings. Off unless someone who may customize
    /// the board turns them on.
    #[serde(default)]
    pub show_meetings: bool,
    pub created_at: DateTime<Utc>,
}

impl Board {
    /// Whether `typed` is the board's name, as typed to confirm deleting
    /// it: exactly, spaces around it aside.
    pub fn is_named(&self, typed: &str) -> bool {
        typed.trim() == self.name
    }

    /// Private, and you're not on it: you see its name and little else.
    pub fn hidden(&self) -> bool {
        self.visibility == Visibility::Private && !self.membership.is_member()
    }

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
    /// they stay put in the board switcher as you move between them.
    pub boards: Vec<BoardSummary>,
    /// The one you were in last, where the boards icon takes you; the
    /// newest joined if you haven't opened any.
    pub last_visited: Option<Uuid>,
    /// Where in each board you were last (a channel, a space, a page), for
    /// the boards you've opened something in. The boards icon and `/`
    /// open the last board there (see `ui::shell`).
    #[serde(default)]
    pub places: Vec<LastPlace>,
}

impl MyBoards {
    /// Join requests waiting on you, across the boards you manage.
    pub fn pending_count(&self) -> i64 {
        self.boards.iter().map(|board| board.pending_count).sum()
    }

    /// The boards you can invite people onto (`manages`: yours, and those
    /// your role lets you invite to), in the list's order.
    pub fn invitable(&self) -> impl Iterator<Item = &BoardSummary> {
        self.boards.iter().filter(|board| board.manages)
    }

    /// Where you were last in `board`, if you've opened anything in it.
    pub fn place(&self, board: Uuid) -> Option<&str> {
        self.places.iter().find(|place| place.board == board).map(|place| place.path.as_str())
    }
}

/// Where in a board a member was last: the path of what they had open
/// (`/boards/<board>/c/<channel>`). Only paths the router reads as a page
/// inside that board are stored (`ui::is_board_place`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LastPlace {
    pub board: Uuid,
    pub path: String,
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
    /// Members with the board open lately, the one asking included, in the
    /// order they joined it.
    pub active: Vec<PublicUser>,
    /// Every kind of space, the ones this board most likely wants first,
    /// for the new space menu (`backend::space_order`). Empty from servers
    /// before it, which the menu takes as its usual order.
    #[serde(default)]
    pub space_order: Vec<SpaceKind>,
    /// How much of the board's chat reaches the one asking.
    #[serde(default)]
    pub notify: NotifySettings,
}

/// How long, in seconds, a member counts as active after they were last
/// noted with the board open: by the gateway every minute or so
/// (`backend::presence::REFRESH`, plus a ping), or by fetching the side
/// panel without it (`NAV_POLL_MS` in `ui::pages::board`). Only a server
/// that stops without saying waits this out; closing the board says at
/// once.
pub const ACTIVE_TIMEOUT_SECS: i64 = 150;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub user: PublicUser,
    pub requested_at: DateTime<Utc>,
}

pub const MAX_NAME: usize = 120;

/// Checks a new board's name, already trimmed. The browser and the server
/// both run it.
pub fn validate_name(name: &str) -> Result<(), Invalid> {
    if name.is_empty() {
        return Err("give the board a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(Invalid(format!("names are at most {MAX_NAME} characters")));
    }
    check_text(name, "name")
}

/// A board's name as typed, trimmed, if `validate_name` takes it.
pub fn clean_name(name: &str) -> Result<&str, Invalid> {
    let name = name.trim();
    validate_name(name)?;
    Ok(name)
}

/// A board's description as typed, trimmed, if `validate_description`
/// takes it.
pub fn clean_description(description: &str) -> Result<&str, Invalid> {
    let description = description.trim();
    validate_description(description)?;
    Ok(description)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn names_need_something_and_must_fit() {
        assert!(validate_name("Co-op puzzle game").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name(&"x".repeat(MAX_NAME)).is_ok());
        assert!(validate_name(&"x".repeat(MAX_NAME + 1)).is_err());
    }

    #[test]
    fn slugs_round_trip_and_are_the_wire_names() {
        round_trips::<BoardTheme>();
        round_trips::<BoardBackground>();
        round_trips::<BoardImageKind>();
        round_trips::<Visibility>();
        round_trips::<JoinPolicy>();
        serde_is_slug::<BoardTheme>();
        serde_is_slug::<BoardBackground>();
        serde_is_slug::<BoardImageKind>();
        serde_is_slug::<Visibility>();
        serde_is_slug::<JoinPolicy>();
        serializes_as(BoardTheme::Default, "\"default\"");
        serializes_as(BoardBackground::None, "\"none\"");
        serializes_as(JoinPolicy::Request, "\"request\"");
    }

    #[test]
    fn looks_read_unknown_values_as_defaults() {
        for theme in BoardTheme::ALL {
            assert_eq!(BoardTheme::from_slug(theme.slug()), theme);
        }
        assert_eq!(BoardTheme::from_slug("neon"), BoardTheme::Default);
        assert_eq!(BoardBackground::from_slug("image"), BoardBackground::Image);
        assert_eq!(BoardBackground::from_slug("stars"), BoardBackground::None);
        assert_eq!(BoardImageKind::from_slug("icon"), Some(BoardImageKind::Icon));
        assert!(validate_description(&"x".repeat(MAX_DESCRIPTION)).is_ok());
        assert!(validate_description(&"x".repeat(MAX_DESCRIPTION + 1)).is_err());
    }

    #[test]
    fn tiles_keep_their_color_unless_one_is_picked() {
        let id = Uuid::from_u128(9);
        assert_eq!(tile_color(id, None), 3);
        assert_eq!(tile_color(id, Some(1)), 1);
        assert_eq!(tile_color(id, Some(40)), 3, "out of range reads as unpicked");
    }

    #[test]
    fn private_boards_take_invites_only() {
        assert_eq!(JoinPolicy::Open.effective(Visibility::Private), JoinPolicy::Invite);
        assert_eq!(JoinPolicy::Open.effective(Visibility::Public), JoinPolicy::Open);
        assert_eq!(JoinPolicy::from_slug("invite"), JoinPolicy::Invite);
        assert_eq!(Visibility::from_slug("secret"), Visibility::Public);
    }

    #[test]
    fn owners_are_members() {
        assert!(Membership::Owner.is_member());
        assert!(!Membership::Requested.is_member());
    }

    fn summary(name: &str, membership: Membership, manages: bool) -> BoardSummary {
        BoardSummary {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            image_url: None,
            color: None,
            join_policy: JoinPolicy::default(),
            member_count: 1,
            membership,
            pending_count: 0,
            can_post: false,
            manages,
        }
    }

    #[test]
    fn invites_go_onto_the_boards_you_manage_in_order() {
        let mine = MyBoards {
            boards: vec![
                summary("Started", Membership::Owner, true),
                summary("Just on", Membership::Member, false),
                summary("Admin of", Membership::Member, true),
            ],
            last_visited: None,
            places: Vec::new(),
        };
        let names: Vec<&str> = mine.invitable().map(|board| board.name.as_str()).collect();
        assert_eq!(names, ["Started", "Admin of"]);
    }

    #[test]
    fn no_boards_to_manage_means_nothing_to_invite_to() {
        let mine = MyBoards {
            boards: vec![summary("Just on", Membership::Member, false)],
            last_visited: None,
            places: Vec::new(),
        };
        assert_eq!(mine.invitable().count(), 0);
    }
}
