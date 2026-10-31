//! A board's channels, Discord style: text channels to chat in, and voice
//! channels to talk in. Only members see them; the board's owner makes and
//! removes them. A text channel can be for chosen members only (`members`),
//! and a chat is one without a name, among a few members, that any of them
//! can start (`is_chat`), as in Slack.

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
    /// Empty for a chat, which goes by who's in it (`Channel::title`).
    pub name: String,
    /// Only these members see it, in the order they were added; `None` for
    /// a channel the whole board sees.
    #[serde(default)]
    pub members: Option<Vec<Uuid>>,
    /// A chat among `members`: any of them can add people or leave.
    #[serde(default)]
    pub is_chat: bool,
    /// Who made it, if they still have an account.
    #[serde(default)]
    pub created_by: Option<Uuid>,
}

impl Channel {
    pub const MAX_NAME: usize = 60;
    /// The most members a members-only channel or chat may have.
    pub const MAX_MEMBERS: usize = 1000;

    /// What to call it: `#name`'s name, or for a chat, who else is in it,
    /// named by `name_of` (just you, if nobody else is left).
    pub fn title(&self, me: Option<Uuid>, name_of: impl Fn(Uuid) -> Option<String>) -> String {
        if !self.is_chat {
            return self.name.clone();
        }
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let others: Vec<String> = self
            .members
            .iter()
            .flatten()
            .filter(|id| Some(**id) != me)
            .map(|id| name_of(*id).unwrap_or_else(|| "someone who left".to_owned()))
            .collect();
        match others.len() {
            0 => "Just you".to_owned(),
            1..=3 => others.join(", "),
            n => format!("{}, {} and {} others", others[0], others[1], n - 2),
        }
    }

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
