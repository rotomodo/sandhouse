//! What the account page reads and writes, beyond the `User` itself.

use serde::{Deserialize, Serialize};

use super::{slug::slug_enum, user::User};

slug_enum! {
    /// Color theme. `System` follows the OS; the others pin it. The slug is
    /// the `data-theme` attribute value the stylesheets switch on (serde
    /// still uses the variant names).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "theme", rename_all = "lowercase")
    )]
    pub enum Theme {
        #[default]
        System = "system" { label: "Match system" },
        Light = "light" { label: "Light" },
        Dark = "dark" { label: "Dark" },
    }
}

slug_enum! {
    /// How the work items page lays them out. Remembered per person
    /// (`user_settings`), so the side panel's "Work items" opens the way they
    /// last looked at them. The slug is what the work items URL says
    /// (`?layout=kanban`); `from_slug` is `None` for anything else, including
    /// no layout at all: then it's the remembered one.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[cfg_attr(
        feature = "server",
        derive(sqlx::Type),
        sqlx(type_name = "work_items_layout", rename_all = "lowercase")
    )]
    pub enum WorkItemsLayout {
        #[default]
        List = "list",
        Kanban = "kanban",
    }
}

/// Everything the account page shows about the signed-in user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountDetails {
    pub user: User,
    /// Whether email + password sign-in works; changing the email or the
    /// password then asks for the current one.
    pub has_password: bool,
    pub google_linked: bool,
    /// Signs in with Apple (the iOS and macOS apps). Defaults to false for
    /// a server older than the app.
    #[serde(default)]
    pub apple_linked: bool,
    pub theme: Theme,
}

/// Uploaded avatars: the limit on what the browser sends, not what's stored
/// (the server shrinks it to `AVATAR_SIZE` square).
pub const AVATAR_MAX_BYTES: usize = 8 * 1024 * 1024;
pub const AVATAR_SIZE: u32 = 256;

slug_enum! {
    /// The avatar form is a plain multipart post; the server redirects back to
    /// `/account?notice=<slug>` with one of these. Only these fixed messages are
    /// shown, never text from the query string.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum AvatarNotice {
        Saved = "avatar-saved",
        Removed = "avatar-removed",
        TooBig = "avatar-too-big",
        NotAnImage = "avatar-not-image",
        Missing = "avatar-missing",
    }
}

impl AvatarNotice {
    pub fn is_error(self) -> bool {
        !matches!(self, Self::Saved | Self::Removed)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Saved => "New photo saved.",
            Self::Removed => "Photo removed.",
            Self::TooBig => "That file is too big; photos can be up to 8 MB.",
            Self::NotAnImage => "That doesn't look like a photo. Try a JPEG, PNG, WebP or GIF.",
            Self::Missing => "Pick a photo first.",
        }
    }
}

slug_enum! {
    /// How opening an email verification link went. The server redirects to
    /// `/welcome?notice=<slug>` when it worked and `/account/info?notice=<slug>`
    /// when it didn't; as with `AvatarNotice`, only these fixed messages are
    /// shown.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EmailNotice {
        Verified = "email-verified",
        /// Unknown, used, expired, or sent to an address the account has since
        /// changed. One message for all, since the fix is the same: send another.
        LinkDead = "email-link-dead",
    }
}

impl EmailNotice {
    pub fn is_error(self) -> bool {
        self == Self::LinkDead
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Verified => "Your email is confirmed. Thanks!",
            Self::LinkDead => "That link has expired or was already used. Send a new one below.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs_round_trip() {
        round_trips::<Theme>();
        round_trips::<WorkItemsLayout>();
        round_trips::<AvatarNotice>();
        round_trips::<EmailNotice>();
        assert_eq!(EmailNotice::from_slug("avatar-saved"), None);
        assert_eq!(WorkItemsLayout::from_slug(""), None, "nothing means the remembered one");
    }

    #[test]
    fn wire_names_are_unchanged() {
        // Themes go over the wire by their Rust names; the slug is for CSS.
        serializes_as(Theme::System, "\"System\"");
        serializes_as(Theme::Dark, "\"Dark\"");
        serde_is_slug::<WorkItemsLayout>();
    }
}
