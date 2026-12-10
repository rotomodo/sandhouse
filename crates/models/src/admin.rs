//! What the admin pages (`/admin/...`) show about accounts and where they
//! came from. Admins only (`users.is_superuser`); see docs/guides/admin.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    matching::Member,
    onboarding::Intent,
    permission::Role,
    slug::slug_enum,
    text::{Invalid, not_too_long, trim_in_place},
    user::PublicUser,
};

/// Accounts listed at once, newest first.
pub const USERS_PAGE: i64 = 50;

/// One signed-up account (guests aren't listed), as admins see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdminUser {
    pub user: PublicUser,
    pub email: String,
    pub email_verified: bool,
    pub is_superuser: bool,
    pub suspended: bool,
    pub created_at: DateTime<Utc>,
    /// How they can sign in, in order: `password`, then providers
    /// (`apple`, `google`).
    pub sign_in: Vec<String>,
    /// "How will you use SandHouse?"; `None` before they answered, or for
    /// accounts from before the question.
    pub intent: Option<Intent>,
    /// "I'm a…" from their Find people profile.
    pub member: Option<Member>,
    pub school: Option<String>,
    /// Boards they're in, their own included.
    pub boards: i64,
    /// When their newest session began; `None` once every session has
    /// expired or been signed out.
    pub last_sign_in: Option<DateTime<Utc>>,
    /// The `?src=` tag they signed up with (`signup_sources`); `None` when
    /// they came without one.
    pub source: Option<String>,
}

impl AdminUser {
    /// A confirmed school address, as the Verified student badge counts it.
    pub fn verified_student(&self) -> bool {
        self.email_verified && self.email.to_lowercase().ends_with(".edu")
    }
}

/// Totals over every account, for the top of the Users tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserCounts {
    /// Signed-up accounts, guests not counted.
    pub accounts: i64,
    pub verified: i64,
    pub new_this_week: i64,
    pub new_this_month: i64,
    /// Boards started without signing up, not yet moved to an account.
    pub guests: i64,
}

/// One account in full, for its own admin page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdminUserDetail {
    pub account: AdminUser,
    pub bio: Option<String>,
    /// Boards they're in or have asked to join, most recently visited first.
    pub boards: Vec<AdminBoard>,
    /// Sessions not yet expired or signed out.
    pub sessions: i64,
    /// Accepted friend requests, either way.
    pub friends: i64,
    pub posts: i64,
    /// Reports about them, open or closed.
    pub reports_about: i64,
    /// Reports they made.
    pub reports_made: i64,
}

/// A board an account is in, as its admin page lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdminBoard {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// Members who have joined, them included.
    pub members: i64,
    /// `None` while they've only asked to join.
    pub joined_at: Option<DateTime<Utc>>,
    pub last_visited_at: Option<DateTime<Utc>>,
}

/// How far one source's sign-ups got, for the Sources page. `source` is
/// `None` for sign-ups without a tag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFunnel {
    pub source: Option<String>,
    pub signups: i64,
    pub verified: i64,
    /// Listed in Find people (`match_card_listed`).
    pub listed: i64,
    /// At least one accepted friend request.
    pub has_a_friend: i64,
    /// On a board with someone else who has joined it.
    pub on_a_team: i64,
}

/// Boards at least four weeks old, with two or more members, two of whom
/// opened it in the last week, by where the board's owner came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceTeams {
    pub source: Option<String>,
    pub active_teams: i64,
}

/// Everything the Sources page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceReport {
    /// Most sign-ups first.
    pub funnel: Vec<SourceFunnel>,
    /// Most teams first; all time.
    pub teams: Vec<SourceTeams>,
}

slug_enum! {
    /// How far back to look: the Users filter's "Joined", and the Sources
    /// page's window.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Since {
        Today = "today" { label: "Today" },
        Week = "week" { label: "Past 7 days" },
        Month = "month" { label: "Past 30 days" },
        Quarter = "quarter" { label: "Past 90 days" },
        Year = "year" { label: "Past year" },
    }
}

impl Since {
    pub fn days(self) -> i32 {
        match self {
            Since::Today => 1,
            Since::Week => 7,
            Since::Month => 30,
            Since::Quarter => 90,
            Since::Year => 365,
        }
    }
}

slug_enum! {
    /// One way of signing in, for the Users filter.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum SignInWay {
        Password = "password" { label: "Password" },
        Google = "google" { label: "Google" },
        Apple = "apple" { label: "Apple" },
    }
}

slug_enum! {
    /// The Users filter's "Status".
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum AccountStatus {
        Admin = "admin" { label: "Admin" },
        Suspended = "suspended" { label: "Suspended" },
        Unverified = "unverified" { label: "Unverified email" },
        Student = "student" { label: "Verified student" },
    }
}

/// The Users filter's "Source": sign-ups without a tag, or with this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceFilter {
    Untagged,
    Tag(String),
}

impl SourceFilter {
    /// What stands for `Untagged` in an address. Not a tag a link can carry
    /// (those are `[a-z0-9_-]`), so it can't clash with one.
    pub const UNTAGGED: &str = "(none)";
    /// As long as a tag can be.
    pub const MAX: usize = 40;

    /// As it goes in an address.
    pub fn slug(&self) -> &str {
        match self {
            SourceFilter::Untagged => Self::UNTAGGED,
            SourceFilter::Tag(tag) => tag,
        }
    }

    fn parse(raw: &str) -> Result<Option<Self>, Invalid> {
        let raw = raw.trim();
        not_too_long(raw, Self::MAX, "source")?;
        Ok(match raw {
            "" => None,
            Self::UNTAGGED => Some(SourceFilter::Untagged),
            tag => Some(SourceFilter::Tag(tag.to_lowercase())),
        })
    }
}

/// What the Users list is narrowed to, Django admin's filters: all of them
/// at once. Read from the page's address and again by the server, from the
/// same strings, so a link to a filtered list works.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserFilter {
    /// Part of an email or username.
    pub text: Option<String>,
    pub source: Option<SourceFilter>,
    pub sign_in: Option<SignInWay>,
    pub status: Option<AccountStatus>,
    pub joined: Option<Since>,
}

impl UserFilter {
    /// From the address's values; empty means no filter, and an unknown
    /// slug is dropped, as an old link's might be.
    pub fn parse(text: &str, source: &str, sign_in: &str, status: &str, joined: &str) -> Result<Self, Invalid> {
        Ok(Self {
            text: UserSearch::clean(Some(text.to_owned()))?,
            source: SourceFilter::parse(source)?,
            sign_in: SignInWay::from_slug(sign_in),
            status: AccountStatus::from_slug(status),
            joined: Since::from_slug(joined),
        })
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What the Users list asks the server for: the filter as slugs, as the
/// page's address has them, and where the page starts. Its own type so it
/// goes as one query string.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserQuery {
    pub text: String,
    pub source: String,
    pub sign_in: String,
    pub status: String,
    pub joined: String,
    /// Accounts that joined before this: the last of the page before.
    pub before: Option<DateTime<Utc>>,
}

impl UserQuery {
    pub fn new(filter: &UserFilter, before: Option<DateTime<Utc>>) -> Self {
        Self {
            text: filter.text.clone().unwrap_or_default(),
            source: filter.source.as_ref().map(|source| source.slug().to_owned()).unwrap_or_default(),
            sign_in: filter.sign_in.map(|way| way.slug().to_owned()).unwrap_or_default(),
            status: filter.status.map(|status| status.slug().to_owned()).unwrap_or_default(),
            joined: filter.joined.map(|since| since.slug().to_owned()).unwrap_or_default(),
            before,
        }
    }

    /// The filter it carries (`UserFilter::parse`).
    pub fn filter(&self) -> Result<UserFilter, Invalid> {
        UserFilter::parse(&self.text, &self.source, &self.sign_in, &self.status, &self.joined)
    }
}

/// What admins type to find an account: part of an email or username.
pub struct UserSearch;

impl UserSearch {
    pub const MAX: usize = 100;

    /// Trimmed, and `None` when empty.
    pub fn clean(text: Option<String>) -> Result<Option<String>, Invalid> {
        let Some(mut text) = text else {
            return Ok(None);
        };
        trim_in_place(&mut text);
        not_too_long(&text, Self::MAX, "search")?;
        Ok(Some(text).filter(|text| !text.is_empty()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_is_trimmed_and_empty_means_none() {
        assert_eq!(UserSearch::clean(None).unwrap(), None);
        assert_eq!(UserSearch::clean(Some("   ".into())).unwrap(), None);
        assert_eq!(UserSearch::clean(Some("  maya@ ".into())).unwrap().as_deref(), Some("maya@"));
        assert!(UserSearch::clean(Some("x".repeat(UserSearch::MAX + 1))).is_err());
    }

    #[test]
    fn slugs_round_trip() {
        crate::slug::testing::round_trips::<Since>();
        crate::slug::testing::round_trips::<SignInWay>();
        crate::slug::testing::round_trips::<AccountStatus>();
    }

    #[test]
    fn a_filter_reads_back_from_its_address() {
        let filter = UserFilter::parse(" maya ", "TT", "google", "student", "week").unwrap();
        assert_eq!(filter.text.as_deref(), Some("maya"));
        assert_eq!(filter.source, Some(SourceFilter::Tag("tt".into())));
        assert_eq!(filter.sign_in, Some(SignInWay::Google));
        assert_eq!(filter.status, Some(AccountStatus::Student));
        assert_eq!(filter.joined, Some(Since::Week));

        let untagged = UserFilter::parse("", SourceFilter::UNTAGGED, "", "", "").unwrap();
        assert_eq!(untagged.source, Some(SourceFilter::Untagged));

        // And through the query the server gets.
        assert_eq!(UserQuery::new(&filter, None).filter().unwrap(), filter);
        assert_eq!(UserQuery::new(&untagged, None).filter().unwrap(), untagged);
    }

    #[test]
    fn empty_and_unknown_values_are_no_filter() {
        assert!(UserFilter::parse("", "", "", "", "").unwrap().is_empty());
        assert!(UserFilter::parse("  ", " ", "fax", "vip", "decade").unwrap().is_empty());
        assert!(UserFilter::parse("", &"x".repeat(SourceFilter::MAX + 1), "", "", "").is_err());
    }
}
