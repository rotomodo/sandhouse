//! What the discovery endpoints return beyond posts.

use serde::{Deserialize, Serialize};

use super::user::PublicUser;

/// Someone who might fit a post: what anyone can see of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersonMatch {
    pub user: PublicUser,
    pub bio: Option<String>,
}
