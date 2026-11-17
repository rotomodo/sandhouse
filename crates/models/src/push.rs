//! Notifications outside the app: what the desktop apps show as system
//! notifications (`api::push::recent`), and what the iOS app gets pushed
//! (`backend::push`), said the same way.

use serde::{Deserialize, Serialize};

use crate::text::Invalid;

/// One notification, ready to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushNotice {
    /// Increasing: a desktop app asks for what's after the last it showed.
    pub id: i64,
    pub title: String,
    pub body: String,
    /// Where clicking it goes: a path in the app (`/messages/<id>`).
    pub path: String,
    /// What it's part of (a conversation, a board), so the system can
    /// group them.
    pub thread: String,
}

/// What a desktop app hasn't shown yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushFeed {
    /// The id to ask after next time.
    pub cursor: i64,
    /// Oldest first.
    pub notices: Vec<PushNotice>,
}

/// An iOS device token (APNs', in hex) as kept: trimmed and lowercased.
pub fn normalize_device_token(token: &str) -> String {
    token.trim().to_ascii_lowercase()
}

/// Checks a token that's been through `normalize_device_token`: hex, and
/// a plausible length (32 bytes today; Apple says not to count on it).
pub fn validate_device_token(token: &str) -> Result<(), Invalid> {
    if !(32..=200).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("that isn't a device token".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_tokens_are_hex_of_a_plausible_length() {
        let token = normalize_device_token(&format!("  {}  ", "AB".repeat(32)));
        assert_eq!(token, "ab".repeat(32));
        assert!(validate_device_token(&token).is_ok());
        assert!(validate_device_token("ab12").is_err(), "too short");
        assert!(validate_device_token(&"zz".repeat(32)).is_err(), "not hex");
    }
}
