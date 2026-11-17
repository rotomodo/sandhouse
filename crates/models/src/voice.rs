//! Voice calls: what joining a voice channel hands the browser, and the
//! limits on it.
//!
//! Audio and screens go through a media server (LiveKit, its own container;
//! see docs/guides/voice.md): each browser sends its microphone and screen
//! there once, and it passes them on to everyone else in the channel. The
//! app only decides who may join a channel's room, with a short-lived
//! token, and takes people out of it again.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::text::Invalid;

/// The most people in one voice channel.
pub const MAX_IN_CALL: usize = 25;

/// What joining a voice channel gives the browser: where the media server
/// is and the token that lets it into the channel's room. The token only
/// lets it in for a few minutes; the server renews it once it's in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceTicket {
    /// The media server's websocket address (`wss://…/livekit`).
    pub url: String,
    pub token: String,
}

/// Which app or tab is in a call, and what to call it to the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceDevice {
    /// Made fresh each time the app or tab starts: only it checks in or
    /// leaves, so another device joining moves the call rather than both
    /// holding it.
    pub session: Uuid,
    /// "Mac app", "Chrome on Windows".
    pub label: String,
}

impl VoiceDevice {
    /// The longest a device's label may be, in characters.
    pub const MAX_LABEL: usize = 40;

    /// Trims the label, and checks it's short and on one line.
    pub fn validate(mut self) -> Result<Self, Invalid> {
        let label = self.label.trim();
        if label.chars().count() > Self::MAX_LABEL {
            return Err(Invalid(format!("a device's name is at most {} characters", Self::MAX_LABEL)));
        }
        if label.chars().any(char::is_control) {
            return Err("a device's name is one line of text".into());
        }
        self.label = label.to_owned();
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(label: &str) -> VoiceDevice {
        VoiceDevice { session: Uuid::nil(), label: label.into() }
    }

    #[test]
    fn device_labels_are_short_single_lines() {
        assert_eq!(device("  Mac app ").validate().unwrap().label, "Mac app");
        assert!(device(&"x".repeat(VoiceDevice::MAX_LABEL)).validate().is_ok());
        assert!(device(&"x".repeat(VoiceDevice::MAX_LABEL + 1)).validate().is_err());
        assert!(device("Mac\napp").validate().is_err());
    }
}
