//! What the admin page (`/admin`) shows about accounts: the Users tab.
//! Admins only (`users.is_superuser`); see docs/guides/admin.md.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    matching::Member,
    onboarding::Intent,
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
}
