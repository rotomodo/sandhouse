//! What a board's members may do. Each thing someone might be allowed is a
//! `Permission`; a member holds a set of them (`Permissions`), from their
//! role:
//!
//! - a **built-in role** (`Role`: viewer, collaborator, editor, admin,
//!   owner), which comes with a default set (`Role::default_permissions`)
//!   that a board can change for itself, except the owner's, who can always
//!   do everything;
//! - or a **custom role** the board made (`CustomRole`): a name and a set,
//!   often started from a built-in one's.
//!
//! IAM's rule of not handing out more than you hold keeps it safe: you
//! change someone, give a role or edit one only if what's involved is a
//! strict part of what you hold (`Access::can_handle`, `Access::can_grant`).
//! The owner is the exception, and nobody but them makes admins, since an
//! admin's set is all of it.
//!
//! The database resolves the same thing (`board_member_permissions()` in
//! the migration), for the queries that need it.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::slug::slug_enum;
use crate::text::{Invalid, at_most, required, trim_in_place};

slug_enum! {
    /// Something a member may or may not do on a board. The slug is what the
    /// database stores (`TEXT[]`); serde uses the variant names, and sets of
    /// them (`Permissions`) go over the wire as a bitmask of their positions
    /// here, so new ones go at the end.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    pub enum Permission {
        /// Add and change pages, work items, decks and cards.
        Edit = "content.edit" {
            label: "Edit content",
            description: "Add and change pages, work items, decks and cards.",
        },
        /// Add, rename, reorder and set up spaces.
        Spaces = "spaces.manage" {
            label: "Manage spaces",
            description: "Add, rename and reorder project spaces.",
        },
        /// Schedule meetings and change them.
        Meetings = "meetings.schedule" {
            label: "Schedule meetings",
            description: "Schedule meetings and change them.",
        },
        /// Move things to the trash, restore them, delete them for good, and
        /// cancel anyone's meeting.
        Delete = "content.delete" {
            label: "Delete content",
            description: "Move things to the trash, restore or delete them, and cancel anyone's meeting.",
        },
        /// Let people in, invite them, turn down requests to join.
        Invite = "members.invite" {
            label: "Let people in",
            description: "Let people in, invite them, and turn requests down.",
        },
        /// Change members' roles, take them off the board, and pick the role
        /// people who join start with.
        Members = "members.manage" {
            label: "Manage members",
            description: "Change members' roles, remove them, and pick what people who join start as.",
        },
        /// Create, change and delete roles.
        Roles = "roles.manage" {
            label: "Manage roles",
            description: "Create, change and delete roles.",
        },
        /// Add and remove channels.
        Channels = "channels.manage" {
            label: "Manage channels",
            description: "Add and remove text and voice channels.",
        },
        /// Make spaces public: wikis, diagrams, slides and study spaces.
        /// (The slug is from when only wikis could be; roles store it.)
        Publish = "wiki.publish" {
            label: "Publish spaces",
            description: "Make wikis, diagrams, slides and study spaces readable by anyone with the link.",
        },
        /// Change the board's name, picture, color, theme, background and
        /// overview.
        Customize = "board.customize" {
            label: "Customize the board",
            description: "Change the board's name, picture, color, theme, background and overview.",
        },
        /// Who can find and join the board, the posts about it, and MCP.
        Settings = "board.settings" {
            label: "Board settings",
            description: "Decide who can find and join the board, manage posts about it, and turn MCP on.",
        },
        /// Post about the board on Discover.
        Post = "board.post" {
            label: "Post on Discover",
            description: "Write posts about the board on Discover.",
        },
        /// Read the board through MCP (an AI assistant or other tool acting
        /// for the member).
        McpRead = "mcp.read" {
            label: "Read through MCP",
            description: "Connect an AI assistant or other MCP client to read the board.",
        },
        /// Change things through MCP: still only what the rest of the set
        /// allows.
        McpWrite = "mcp.write" {
            label: "Write through MCP",
            description: "Let that client make changes, within what the rest of the role allows.",
        },
        /// Make, change and delete the board's webhooks: other apps
        /// posting in its channels.
        Integrations = "integrations.manage" {
            label: "Manage integrations",
            description: "Add webhooks that let other apps post in the board's channels, and change or remove them.",
        },
    }
}

/// Permissions, grouped as the settings page lists them.
pub const PERMISSION_GROUPS: [(&str, &[Permission]); 3] = [
    ("Content", &[Permission::Edit, Permission::Spaces, Permission::Meetings, Permission::Delete]),
    (
        "Board",
        &[
            Permission::Invite,
            Permission::Members,
            Permission::Roles,
            Permission::Channels,
            Permission::Publish,
            Permission::Customize,
            Permission::Settings,
            Permission::Integrations,
            Permission::Post,
        ],
    ),
    ("MCP", &[Permission::McpRead, Permission::McpWrite]),
];

impl Permission {
    /// The error when someone without it tries.
    pub fn refusal(self) -> &'static str {
        match self {
            Permission::Edit => "your role here can't change anything; ask an admin for one that can",
            Permission::Spaces => "your role here can't add or change spaces",
            Permission::Meetings => "your role here can't schedule meetings",
            Permission::Delete => "your role here can't delete things",
            Permission::Invite => "your role here can't let people in",
            Permission::Members => "your role here can't change members",
            Permission::Roles => "your role here can't change roles",
            Permission::Channels => "your role here can't add or remove channels",
            Permission::Publish => "your role here can't make spaces public",
            Permission::Customize => "your role here can't change how the board looks",
            Permission::Settings => "your role here can't change the board's settings",
            Permission::Post => "your role here can't post about the board",
            Permission::McpRead | Permission::McpWrite => "your role here can't use MCP",
            Permission::Integrations => "your role here can't manage integrations",
        }
    }

    fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// A set of permissions. Goes over the wire as a bitmask, and into the
/// database as slugs (`to_slugs`, `from_slugs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Permissions(u32);

impl Permissions {
    pub const NONE: Permissions = Permissions(0);

    pub fn all() -> Permissions {
        Permissions::of(&Permission::ALL)
    }

    pub fn of(permissions: &[Permission]) -> Permissions {
        Permissions(permissions.iter().fold(0, |bits, permission| bits | permission.bit()))
    }

    pub fn has(self, permission: Permission) -> bool {
        self.0 & permission.bit() != 0
    }

    pub fn with(self, permission: Permission, on: bool) -> Permissions {
        match on {
            true => Permissions(self.0 | permission.bit()),
            false => Permissions(self.0 & !permission.bit()),
        }
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Every permission in `self` is in `other`.
    pub fn within(self, other: Permissions) -> bool {
        self.0 & !other.0 == 0
    }

    /// `within`, and `other` holds something more.
    pub fn strictly_within(self, other: Permissions) -> bool {
        self.within(other) && self != other
    }

    pub fn iter(self) -> impl Iterator<Item = Permission> {
        Permission::ALL.into_iter().filter(move |permission| self.has(*permission))
    }

    pub fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Unknown slugs (from a newer server, or a permission since removed)
    /// are dropped.
    pub fn from_slugs<S: AsRef<str>>(slugs: &[S]) -> Permissions {
        let known: Vec<Permission> = slugs.iter().filter_map(|slug| Permission::from_slug(slug.as_ref())).collect();
        Permissions::of(&known)
    }

    pub fn to_slugs(self) -> Vec<String> {
        self.iter().map(|permission| permission.slug().to_owned()).collect()
    }
}

slug_enum! {
    /// A built-in role. Each comes with a default set of permissions
    /// (`default_permissions`), which a board may change for itself; the owner
    /// is whoever started the board. `ALL` is least to most; the description
    /// says what it's for, for the settings page.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "board_role", rename_all = "lowercase"))]
    pub enum Role {
        Viewer = "viewer" {
            label: "Viewer",
            description: "Reads everything, chats, studies, and says whether they're coming to meetings.",
        },
        #[default]
        Collaborator = "collaborator" {
            label: "Collaborator",
            description: "Adds and edits pages, work items, spaces, cards and meetings, but doesn't delete them.",
        },
        Editor = "editor" {
            label: "Editor",
            description: "Can also move things to the trash, restore them, delete them for good, and cancel any meeting.",
        },
        Admin = "admin" {
            label: "Admin",
            description: "Can also let people in, change their roles, manage channels, publish wikis and change the board's settings.",
        },
        Owner = "owner" {
            label: "Owner",
            description: "Can do everything.",
        },
    }
}

impl Role {
    /// What a member can be given: anything but owner.
    pub const ASSIGNABLE: [Role; 4] = [Role::Viewer, Role::Collaborator, Role::Editor, Role::Admin];
    /// Built-in roles people who join can start as (a board's own roles
    /// can be picked too).
    pub const DEFAULTS: [Role; 3] = [Role::Viewer, Role::Collaborator, Role::Editor];

    /// What it allows unless the board changed it. Must match
    /// `builtin_role_permissions()` in the migration.
    pub fn default_permissions(self) -> Permissions {
        use Permission::*;
        match self {
            Role::Viewer => Permissions::NONE,
            Role::Collaborator => Permissions::of(&[Edit, Spaces, Meetings, McpRead, McpWrite]),
            Role::Editor => Permissions::of(&[Edit, Spaces, Meetings, Delete, McpRead, McpWrite]),
            Role::Admin | Role::Owner => Permissions::all(),
        }
    }
}

/// A role a member can have: built in, or one of the board's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoleRef {
    Builtin(Role),
    Custom(Uuid),
}

impl Default for RoleRef {
    fn default() -> Self {
        RoleRef::Builtin(Role::default())
    }
}

impl RoleRef {
    /// For a `<select>`: the built-in role's slug, or the custom role's id.
    pub fn value(self) -> String {
        match self {
            RoleRef::Builtin(role) => role.slug().to_owned(),
            RoleRef::Custom(id) => id.to_string(),
        }
    }

    pub fn from_value(value: &str) -> Option<RoleRef> {
        Role::from_slug(value).map(RoleRef::Builtin).or_else(|| value.parse().ok().map(RoleRef::Custom))
    }
}

/// A built-in role as a board has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuiltinRole {
    pub role: Role,
    pub permissions: Permissions,
    /// Whether the board changed it from `Role::default_permissions`.
    pub customized: bool,
    pub member_count: i64,
}

/// One of a board's own roles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomRole {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub permissions: Permissions,
    pub member_count: i64,
}

impl CustomRole {
    pub const MAX_NAME: usize = 40;
    pub const MAX_DESCRIPTION: usize = 200;
    /// How many a board can have.
    pub const MAX_PER_BOARD: i64 = 30;
}

/// What someone writes to make or change a custom role.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomRoleInput {
    pub name: String,
    pub description: String,
    pub permissions: Permissions,
}

impl CustomRoleInput {
    fn normalize(&mut self) {
        trim_in_place(&mut self.name);
        trim_in_place(&mut self.description);
    }

    /// `normalize`, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        self.normalize();
        self.validate()?;
        Ok(self)
    }

    /// Checks a normalized input. The browser and the server both run it.
    pub fn validate(&self) -> Result<(), Invalid> {
        required(&self.name, "give the role a name")?;
        at_most(&self.name, CustomRole::MAX_NAME, "role names are")?;
        if Role::from_slug(&self.name.to_lowercase()).is_some() {
            return Err("that's the name of a built-in role".into());
        }
        at_most(&self.description, CustomRole::MAX_DESCRIPTION, "descriptions are")
    }
}

/// Where a member stands: their role and what it lets them do.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Access {
    /// Their built-in role; `Viewer` when they have a custom one.
    pub role: Role,
    /// Their custom role, if they have one.
    pub custom_role: Option<Uuid>,
    /// The custom role's name, or the built-in one's label.
    pub role_name: String,
    pub permissions: Permissions,
}

impl Access {
    /// A built-in role's access, with the board's set for it.
    pub fn builtin(role: Role, permissions: Permissions) -> Access {
        let permissions = if role == Role::Owner { Permissions::all() } else { permissions };
        Access { role, custom_role: None, role_name: role.label().to_owned(), permissions }
    }

    pub fn is_owner(&self) -> bool {
        self.role == Role::Owner
    }

    pub fn can(&self, permission: Permission) -> bool {
        self.is_owner() || self.permissions.has(permission)
    }

    pub fn role_ref(&self) -> RoleRef {
        match self.custom_role {
            Some(id) => RoleRef::Custom(id),
            None => RoleRef::Builtin(self.role),
        }
    }

    /// Whether you may change or remove a member who has `theirs`: never
    /// the owner; anyone else for the owner; and for others with
    /// `Permission::Members`, those who hold strictly less than they do.
    /// (Callers also stop you changing yourself.)
    pub fn can_handle(&self, theirs: &Access) -> bool {
        if theirs.is_owner() {
            return false;
        }
        self.is_owner() || (self.can(Permission::Members) && theirs.permissions.strictly_within(self.permissions))
    }

    /// Whether you may give someone a role allowing `permissions`
    /// (`Permission::Members`), or define one that does
    /// (`Permission::Roles`, with `needs` saying which): only less than
    /// you hold yourself, unless you're the owner. So only the owner makes
    /// admins.
    pub fn can_grant(&self, needs: Permission, permissions: Permissions) -> bool {
        self.is_owner() || (self.can(needs) && permissions.strictly_within(self.permissions))
    }

    /// Whether the board's settings page has anything for you.
    pub fn sees_settings(&self) -> bool {
        use Permission::*;
        [Invite, Members, Roles, Customize, Settings, Integrations, Post]
            .into_iter()
            .any(|permission| self.can(permission))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;
    use Permission::*;

    fn member(role: Role) -> Access {
        Access::builtin(role, role.default_permissions())
    }

    fn custom(permissions: &[Permission]) -> Access {
        Access {
            role: Role::Viewer,
            custom_role: Some(Uuid::nil()),
            role_name: "Custom".into(),
            permissions: Permissions::of(permissions),
        }
    }

    #[test]
    fn slugs_round_trip_and_unknown_ones_drop() {
        round_trips::<Permission>();
        round_trips::<Role>();
        let set = Permissions::of(&[Edit, McpRead]);
        assert_eq!(Permissions::from_slugs(&set.to_slugs()), set);
        assert_eq!(Permissions::from_slugs(&["content.edit", "made.up"]), Permissions::of(&[Edit]));
    }

    #[test]
    fn wire_names_and_bits_are_unchanged() {
        // Permissions go over the wire by their Rust names, and in sets by
        // their position.
        serializes_as(Permission::Edit, "\"Edit\"");
        serializes_as(Permission::McpWrite, "\"McpWrite\"");
        assert_eq!(Permission::Edit.bit(), 1);
        assert_eq!(Permission::McpWrite.bit(), 1 << 13);
        assert_eq!(Permission::Integrations.bit(), 1 << 14);
        serde_is_slug::<Role>();
        serializes_as(Role::Collaborator, "\"collaborator\"");
    }

    #[test]
    fn every_permission_is_listed_once_in_a_group() {
        let grouped: Vec<Permission> = PERMISSION_GROUPS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
        assert_eq!(grouped.len(), Permission::ALL.len());
        assert_eq!(Permissions::of(&grouped), Permissions::all());
    }

    #[test]
    fn built_in_roles_each_add_to_the_one_before() {
        assert!(member(Role::Viewer).permissions.is_empty());
        assert!(member(Role::Collaborator).can(Edit));
        assert!(!member(Role::Collaborator).can(Delete));
        assert!(member(Role::Editor).can(Delete));
        assert!(!member(Role::Editor).can(Members));
        assert!(member(Role::Admin).can(Members));
        for pair in Role::ALL.windows(2) {
            assert!(pair[0].default_permissions().within(pair[1].default_permissions()));
        }
        // MCP is per role, but the board's switch is off until turned on.
        assert!(!member(Role::Viewer).can(McpRead));
        assert!(member(Role::Collaborator).can(McpWrite));
    }

    #[test]
    fn the_owner_can_do_everything_whatever_the_set_says() {
        let owner = Access::builtin(Role::Owner, Permissions::NONE);
        assert!(owner.can(Members) && owner.can(McpWrite));
    }

    #[test]
    fn only_the_owner_handles_admins_and_nobody_handles_the_owner() {
        let (owner, admin, editor) = (member(Role::Owner), member(Role::Admin), member(Role::Editor));
        assert!(admin.can_handle(&editor));
        assert!(!admin.can_handle(&member(Role::Admin)));
        assert!(owner.can_handle(&admin));
        assert!(!owner.can_handle(&owner));
        assert!(!editor.can_handle(&member(Role::Viewer)), "no Members permission");
    }

    #[test]
    fn nobody_hands_out_more_than_they_hold() {
        let (owner, admin) = (member(Role::Owner), member(Role::Admin));
        assert!(admin.can_grant(Members, Role::Editor.default_permissions()));
        assert!(!admin.can_grant(Members, Role::Admin.default_permissions()));
        assert!(owner.can_grant(Members, Role::Admin.default_permissions()));

        let moderator = custom(&[Members, Invite, Edit]);
        assert!(moderator.can_grant(Members, Permissions::NONE));
        assert!(moderator.can_grant(Members, Permissions::of(&[Edit])));
        assert!(!moderator.can_grant(Members, Permissions::of(&[Edit, Delete])), "can't give Delete");
        assert!(!moderator.can_grant(Roles, Permissions::NONE), "no Roles permission");
        assert!(moderator.can_handle(&member(Role::Viewer)));
        assert!(!moderator.can_handle(&member(Role::Collaborator)), "they hold things the moderator doesn't");
    }

    #[test]
    fn role_values_round_trip() {
        let id = Uuid::from_u128(7);
        for role in [RoleRef::Builtin(Role::Editor), RoleRef::Custom(id)] {
            assert_eq!(RoleRef::from_value(&role.value()), Some(role));
        }
        assert_eq!(RoleRef::from_value("nope"), None);
    }

    #[test]
    fn custom_roles_need_their_own_name() {
        let input = |name: &str| CustomRoleInput { name: name.into(), description: String::new(), permissions: Permissions::NONE };
        assert!(input("Moderator").validate().is_ok());
        assert!(input("").validate().is_err());
        assert!(input("Admin").validate().is_err());
        assert!(input(&"x".repeat(CustomRole::MAX_NAME + 1)).validate().is_err());
    }
}
