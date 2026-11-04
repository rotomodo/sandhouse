//! Notifications outside the app: what the desktop apps show as system
//! notifications (`api::push::recent`), and what the iOS app gets pushed
//! (`backend::push`), said the same way.

use serde::{Deserialize, Serialize};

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
