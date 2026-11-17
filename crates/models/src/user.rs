use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::safety::check_text;
use crate::text::{Invalid, at_most, not_too_long, trim_in_place};
use url::{Host, Url};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: Option<String>,
    pub email: String,
    pub is_superuser: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Set once the owner opened a verification link we emailed, or for
    /// emails Google vouched for; cleared when the email changes.
    pub email_verified: bool,
    /// The Google photo or an uploaded one; `None` shows a default insect.
    pub avatar_url: Option<String>,
    /// A few lines about themselves; `None` until they write one.
    pub bio: Option<String>,
    /// Links to their other profiles (GitHub, LinkedIn, a site…), in the
    /// order they chose. Always https; see `ProfileInput`. Each shows with
    /// its site's icon, looked up by `link_domain`.
    pub social_links: Vec<String>,
    /// When an admin suspended the account; `None` in good standing.
    /// Suspended accounts can't sign in, so their owners never see this set.
    pub suspended_at: Option<DateTime<Utc>>,
    /// Someone who started a board without signing in: no email, signed in
    /// on one device only, and let into boards alone. Signing in or up
    /// there moves their boards to the account (see the `guests`
    /// migration).
    pub is_guest: bool,
    /// An app posting through a webhook (`models::webhook`), not a
    /// person: no email, never signed in, and on no board.
    #[serde(default)]
    pub is_app: bool,
}

impl User {
    pub const MIN_USERNAME: usize = 3;
    pub const MAX_USERNAME: usize = 30;

    /// The username if one is set, otherwise the email.
    pub fn display_name(&self) -> &str {
        if self.is_guest {
            return "Guest";
        }
        self.username.as_deref().unwrap_or(&self.email)
    }

    /// Whether `typed` is this account's email, as typed to confirm
    /// something: spaces around it and case aside.
    pub fn is_email(&self, typed: &str) -> bool {
        typed.trim().eq_ignore_ascii_case(&self.email)
    }

    /// A username as typed, trimmed, if `validate_username` takes it.
    pub fn clean_username(name: &str) -> Result<String, Invalid> {
        let name = name.trim();
        Self::validate_username(name)?;
        Ok(name.to_owned())
    }

    /// ASCII letters, digits, `_` and `-`, so names are easy to type, can go
    /// in a URL as-is, and can't impersonate each other with lookalike
    /// characters. Case is kept for display; uniqueness ignores it (see the
    /// `users_username_key` index).
    pub fn validate_username(name: &str) -> Result<(), Invalid> {
        let len = name.chars().count();
        if !(Self::MIN_USERNAME..=Self::MAX_USERNAME).contains(&len) {
            return Err(Invalid(format!("usernames are {} to {} characters", Self::MIN_USERNAME, Self::MAX_USERNAME,)));
        }
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err("usernames can only use letters, numbers, _ and -".into());
        }
        if RESERVED_USERNAMES.contains(&name.to_ascii_lowercase().as_str()) {
            return Err("that username is reserved".into());
        }
        check_text(name, "username")
    }
}

/// What the account page's profile form sends: the bio and links, replacing
/// the old ones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileInput {
    pub bio: String,
    pub social_links: Vec<String>,
}

impl ProfileInput {
    pub const MAX_BIO: usize = 500;
    pub const MAX_LINKS: usize = 6;
    pub const MAX_LINK: usize = 300;

    /// Trims everything, drops blank and repeated links, and adds `https://`
    /// to links pasted without a scheme (`github.com/maya`). Call before
    /// `validate`.
    pub fn normalize(&mut self) {
        trim_in_place(&mut self.bio);
        let mut links: Vec<String> = Vec::new();
        for link in &self.social_links {
            let link = link.trim();
            if link.is_empty() {
                continue;
            }
            let link = if link.contains("://") { link.to_owned() } else { format!("https://{link}") };
            if !links.contains(&link) {
                links.push(link);
            }
        }
        self.social_links = links;
    }

    /// `normalize`, then `validate`: what to save, or why not.
    pub fn clean(mut self) -> Result<Self, Invalid> {
        self.normalize();
        self.validate()?;
        Ok(self)
    }

    /// The same limits the database enforces, plus well-formed links.
    pub fn validate(&self) -> Result<(), Invalid> {
        not_too_long(&self.bio, Self::MAX_BIO, "your bio")?;
        if self.social_links.len() > Self::MAX_LINKS {
            return Err(Invalid(format!("at most {} links", Self::MAX_LINKS)));
        }
        for link in &self.social_links {
            at_most(link, Self::MAX_LINK, "links are")?;
            if link_domain(link).is_none() {
                return Err(Invalid(format!("{link} doesn't look like a web address (they start with https://)")));
            }
        }
        check_text(&self.bio, "bio")
    }

    /// The bio as stored: `None` when blank.
    pub fn bio(&self) -> Option<&str> {
        Some(self.bio.as_str()).filter(|bio| !bio.is_empty())
    }

    /// The links' sites (`link_domain`), for their icons: after `validate`,
    /// one a link.
    pub fn link_domains(&self) -> Vec<String> {
        self.social_links.iter().filter_map(|link| link_domain(link)).collect()
    }
}

/// A profile's address as asked for (`/u/<handle>`: a username or an id),
/// trimmed; `None` if it's empty or longer than any username or id, so
/// not worth looking up.
pub fn profile_handle(handle: &str) -> Option<&str> {
    const MAX_HANDLE: usize = 64;
    let handle = handle.trim();
    (!handle.is_empty() && handle.len() <= MAX_HANDLE).then_some(handle)
}

/// The site a profile link points at, for its label and icon: the host,
/// lowercased and without `www.`, e.g. `github.com` for
/// `https://www.GitHub.com/maya`. International names come back in their
/// ASCII (punycode) form, so a lookalike can't pass for a familiar site.
/// `None` unless the link is https to a real domain name (no IP addresses,
/// no `localhost`).
pub fn link_domain(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let host = host.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    is_link_domain(host).then(|| host.to_owned())
}

/// Whether `domain` is shaped like what `link_domain` returns: dotted
/// labels of lowercase letters, digits and `-`.
pub fn is_link_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// Where a link's site icon is served (see `backend::link_icons`).
pub fn link_icon_url(domain: &str) -> String {
    format!("/api/link-icons/{domain}")
}

/// Names that would pass for the site or a staff account, or clash with our
/// own paths if profiles get `/<username>` URLs. Compared lowercased.
const RESERVED_USERNAMES: &[&str] = &[
    "account",
    "admin",
    "administrator",
    "api",
    "help",
    "me",
    "mod",
    "moderator",
    "post",
    "root",
    "sandhouse",
    "settings",
    "signin",
    "signout",
    "someone",
    "staff",
    "support",
    "system",
];

/// What anyone can see about a user: authors of posts and comments, the other
/// side of a conversation. No email, which `User` carries for its owner only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicUser {
    pub id: Uuid,
    pub username: Option<String>,
    /// Their photo, as on `User`; `None` shows their default insect.
    pub avatar_url: Option<String>,
}

impl PublicUser {
    pub fn new(id: Uuid, username: Option<String>, avatar_url: Option<String>) -> Self {
        Self { id, username, avatar_url }
    }

    /// For a user a query `LEFT JOIN`ed in (who last edited something, its
    /// assignee…): `None` when there was nobody to join.
    pub fn maybe(id: Option<Uuid>, username: Option<String>, avatar_url: Option<String>) -> Option<Self> {
        id.map(|id| Self::new(id, username, avatar_url))
    }

    /// The username, or a placeholder for users who haven't picked one; the
    /// email fallback `User::display_name` uses would leak it.
    pub fn display_name(&self) -> &str {
        self.username.as_deref().unwrap_or("someone")
    }

    /// What goes in their profile URL (`/u/<handle>`): the username, or the id
    /// for users who haven't picked one.
    pub fn handle(&self) -> String {
        match &self.username {
            Some(username) => username.clone(),
            None => self.id.to_string(),
        }
    }
}

impl From<User> for PublicUser {
    fn from(user: User) -> Self {
        Self { id: user.id, username: user.username, avatar_url: user.avatar_url }
    }
}

/// What anyone can see on someone's profile page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub user: PublicUser,
    pub bio: Option<String>,
    pub social_links: Vec<String>,
    pub joined_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_names_are_trimmed_before_checking() {
        assert_eq!(User::clean_username("  maya ").as_deref(), Ok("maya"));
        assert!(User::clean_username("  ").is_err());
        assert_eq!(crate::auth::clean_email(" maya@test.invalid "), Ok("maya@test.invalid"));
        assert!(crate::auth::clean_email("maya at test").is_err());
    }

    #[test]
    fn usernames() {
        for ok in ["maya", "Maya_2", "a-b", &"x".repeat(30)] {
            assert_eq!(User::validate_username(ok), Ok(()), "{ok:?}");
        }
        for bad in ["", "ab", &"x".repeat(31), "has space", "émile", "a.b", "Admin", "someone"] {
            assert!(User::validate_username(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn link_domains() {
        assert_eq!(link_domain("https://www.GitHub.com/maya").as_deref(), Some("github.com"));
        assert_eq!(link_domain("https://uk.linkedin.com/in/maya?x=1").as_deref(), Some("uk.linkedin.com"));
        assert_eq!(link_domain("https://bücher.example/").as_deref(), Some("xn--bcher-kva.example"));
        for bad in [
            "http://github.com/maya",
            "javascript:alert(1)",
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://user:pw@github.com/",
            "github.com/maya",
        ] {
            assert_eq!(link_domain(bad), None, "{bad}");
        }
    }

    #[test]
    fn profile_links_get_tidied() {
        let mut input = ProfileInput {
            bio: "  hi  ".into(),
            social_links: vec![" github.com/maya ".into(), "".into(), "https://github.com/maya".into()],
        };
        input.normalize();
        assert_eq!(input.bio(), Some("hi"));
        assert_eq!(input.social_links, ["https://github.com/maya"]);
        assert!(input.validate().is_ok());

        input.social_links = vec!["http://example.com".into()];
        assert!(input.validate().is_err());
        input.social_links = vec!["https://a.test".into(); ProfileInput::MAX_LINKS + 1];
        assert!(input.validate().is_err());
    }

    #[test]
    fn handles() {
        let id = Uuid::from_u128(0x1234);
        let mut user = PublicUser { id, username: Some("Maya_2".into()), avatar_url: None };
        assert_eq!(user.handle(), "Maya_2");
        user.username = None;
        assert_eq!(user.handle(), id.to_string());
        assert!(user.handle().parse::<Uuid>().is_ok());
    }
}
