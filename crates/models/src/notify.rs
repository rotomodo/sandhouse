//! How much of a board's chat reaches you when you're not looking: in your
//! inbox, and as notifications on your devices. Set for a board, and for
//! any channel or chat apart from its board (`NotifySettings`); nothing set
//! is every message. See `migrations/*_chat_notifications.sql`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::slug::slug_enum;

slug_enum! {
    /// How much of a board's or a channel's chat reaches you. The slugs
    /// are the `level` columns' values.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum NotifyLevel {
        All = "all" { label: "All messages" },
        Mentions = "mentions" { label: "Only @mentions" },
        Nothing = "nothing" { label: "Nothing" },
    }
}

impl NotifyLevel {
    /// Where nobody has set one.
    pub const DEFAULT: NotifyLevel = NotifyLevel::All;
}

/// Your levels on one board.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySettings {
    /// The board's, if you've set it (`NotifyLevel::DEFAULT` if not).
    pub board: Option<NotifyLevel>,
    /// Channels and chats you've set apart from the board.
    pub channels: Vec<ChannelLevel>,
}

/// A channel's level, set apart from its board's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLevel {
    pub channel_id: Uuid,
    pub level: NotifyLevel,
}

impl NotifySettings {
    /// The board's level: what its channels follow.
    pub fn board_level(&self) -> NotifyLevel {
        self.board.unwrap_or(NotifyLevel::DEFAULT)
    }

    /// `channel`'s own level, if it's set apart from the board.
    pub fn channel_level(&self, channel: Uuid) -> Option<NotifyLevel> {
        self.channels.iter().find(|set| set.channel_id == channel).map(|set| set.level)
    }

    /// What reaches you from `channel`: its own level, or the board's.
    pub fn for_channel(&self, channel: Uuid) -> NotifyLevel {
        self.channel_level(channel).unwrap_or_else(|| self.board_level())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn levels_round_trip_through_their_slugs() {
        round_trips::<NotifyLevel>();
        serde_is_slug::<NotifyLevel>();
    }

    #[test]
    fn channels_follow_the_board_unless_set_apart() {
        let (general, art) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut settings = NotifySettings::default();
        assert_eq!(settings.for_channel(general), NotifyLevel::All);
        settings.board = Some(NotifyLevel::Mentions);
        settings.channels.push(ChannelLevel { channel_id: art, level: NotifyLevel::Nothing });
        assert_eq!(settings.for_channel(general), NotifyLevel::Mentions);
        assert_eq!(settings.for_channel(art), NotifyLevel::Nothing);
        assert_eq!(settings.channel_level(general), None);
    }
}
