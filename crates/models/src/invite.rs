//! Getting people onto a board from outside the app's own invites
//! (`inbox::Invited`, to someone already on SandHouse): a link to copy,
//! which anyone may use until it runs out, and an email, whose link works
//! once. Either opens `/invite/<code>`, where whoever has it joins in the
//! board's default role, whatever its join setting.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{AuthError, clean_email},
    board::Membership,
    user::PublicUser,
};

/// How long an invite link or emailed invite works.
pub const INVITE_EXPIRY: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// `INVITE_EXPIRY` in days, for what people are told.
pub const INVITE_EXPIRY_DAYS: u64 = INVITE_EXPIRY.as_secs() / (24 * 60 * 60);

/// How many characters a code has: 32 random bytes, base64url without
/// padding (`backend::auth::session::new_token`).
pub const CODE_CHARS: usize = 43;

/// Whether `code` could be an invite's, so junk never reaches the
/// database.
pub fn is_code(code: &str) -> bool {
    code.len() == CODE_CHARS && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// An address to email an invite to, trimmed, if it looks like one.
pub fn validate_email(email: &str) -> Result<&str, AuthError> {
    clean_email(email)
}

/// A new invite link: its code, for `/invite/<code>`, and when it stops
/// working.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InviteLink {
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

/// What `/invite/<code>` shows of the board it leads onto, to anyone who
/// has the link, private boards included: having it is being asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InvitePreview {
    pub board: Uuid,
    pub name: String,
    pub description: String,
    pub image_url: Option<String>,
    pub color: Option<i16>,
    pub member_count: i64,
    /// Who made the link.
    pub invited_by: Option<PublicUser>,
    pub expires_at: DateTime<Utc>,
    /// The viewer's; `None` when signed out.
    pub membership: Membership,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invites_last_a_week() {
        assert_eq!(INVITE_EXPIRY_DAYS, 7);
    }

    #[test]
    fn codes_are_43_url_safe_characters() {
        assert!(is_code(&"a".repeat(CODE_CHARS)));
        assert!(is_code(&format!("{}-_", "B".repeat(CODE_CHARS - 2))));
        assert!(!is_code(&"a".repeat(CODE_CHARS - 1)));
        assert!(!is_code(&format!("{}/", "a".repeat(CODE_CHARS - 1))));
        assert!(!is_code(&format!("{}=", "a".repeat(CODE_CHARS - 1))));
    }

    #[test]
    fn emails_are_trimmed_and_checked() {
        assert_eq!(validate_email("  sam@example.com ").ok(), Some("sam@example.com"));
        assert!(validate_email("not an email").is_err());
        assert!(validate_email("@example.com").is_err());
    }
}
