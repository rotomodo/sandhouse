//! What the discovery endpoints return beyond posts.

use serde::{Deserialize, Serialize};

use super::{post::Post, user::PublicUser};

/// The first page of Discover, signed in and unfiltered (see
/// `api::posts::recommended_posts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecommendedPosts {
    pub posts: Vec<Post>,
    /// Picked from anywhere in the feed by what you're into, rather than
    /// the newest few. "Show more" then starts again from the newest,
    /// skipping these.
    pub ranked: bool,
}

// Used for API code, not a Postgres model
/// Someone who might fit a post: what anyone can see of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersonMatch {
    pub user: PublicUser,
    pub bio: Option<String>,
}
