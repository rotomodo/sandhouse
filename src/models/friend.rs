//! Friends: one person asks, the other accepts. Friends' messages skip the
//! Requests folder (see `conversation::Folder`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::user::PublicUser;

/// Where you stand with someone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Friendship {
    #[default]
    None,
    /// You asked; waiting on them.
    Requested,
    /// They asked; waiting on you.
    Incoming,
    Friends,
}

/// Someone on your friends page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub user: PublicUser,
    /// When the request was sent, or for friends, accepted.
    pub since: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FriendLists {
    /// By name.
    pub friends: Vec<Friend>,
    /// Requests to you, newest first.
    pub incoming: Vec<Friend>,
    /// Requests you sent, newest first.
    pub outgoing: Vec<Friend>,
}
