//! A board's channels, Discord style: text channels to chat in, and voice
//! channels that, for now, only show who's in them (no audio yet). Only
//! members see them; the board's owner makes and removes them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{post::check_len, user::PublicUser};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(
    feature = "server",
    derive(sqlx::Type),
    sqlx(type_name = "channel_kind", rename_all = "lowercase")
)]
pub enum ChannelKind {
    Text,
    Voice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Uuid,
    pub board_id: Uuid,
    pub kind: ChannelKind,
    pub name: String,
}

impl Channel {
    pub const MAX_NAME: usize = 60;

    /// Text channel names are written the way Discord shows them: lowercase,
    /// with dashes for spaces ("Level design" is `#level-design`). Voice
    /// channels keep what was typed. Trims either way.
    pub fn normalize_name(kind: ChannelKind, name: &str) -> String {
        let name = name.trim();
        match kind {
            ChannelKind::Voice => name.to_owned(),
            ChannelKind::Text => {
                let mut out = String::new();
                for word in name.split_whitespace() {
                    if !out.is_empty() {
                        out.push('-');
                    }
                    out.push_str(&word.to_lowercase());
                }
                out
            }
        }
    }

    /// Checks a name that's already been through `normalize_name`.
    pub fn validate_name(name: &str) -> Result<(), String> {
        check_len(name, Self::MAX_NAME, "the channel's name")
    }
}

/// A message in a text channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelMessage {
    pub id: Uuid,
    pub channel_id: Uuid,
    pub author: PublicUser,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

impl ChannelMessage {
    pub const MAX_BODY: usize = 4000;

    pub fn validate_body(body: &str) -> Result<(), String> {
        check_len(body, Self::MAX_BODY, "message")
    }
}

/// Someone in a voice channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceMember {
    pub channel_id: Uuid,
    pub user: PublicUser,
    pub muted: bool,
    pub joined_at: DateTime<Utc>,
}

/// How long, in seconds, a voice channel counts someone as in it after the
/// browser last checked in. The browser checks in well inside it (see
/// `ui::shell`'s voice state), so only a tab that's gone drops out.
pub const VOICE_TIMEOUT_SECS: i64 = 30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_channel_names_are_lowercase_and_dashed() {
        assert_eq!(Channel::normalize_name(ChannelKind::Text, "  Level   Design "), "level-design");
        assert_eq!(Channel::normalize_name(ChannelKind::Voice, "  Late Night Jam "), "Late Night Jam");
    }

    #[test]
    fn channel_names_need_something_and_must_fit() {
        assert!(Channel::validate_name("general").is_ok());
        assert!(Channel::validate_name("").is_err());
        assert!(Channel::validate_name(&"x".repeat(Channel::MAX_NAME + 1)).is_err());
    }
}
