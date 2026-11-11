//! What the discovery endpoints return beyond posts.

use serde::{Deserialize, Serialize};

use super::{board::BoardSummary, post::Post, user::PublicUser};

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

/// Boards per Discover Boards view: one page, best first, no "show more".
pub const BOARDS_PAGE: i64 = 24;

/// A public board on Discover's Boards view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListedBoard {
    /// Its name, look, members, how to join and the viewer's standing.
    pub board: BoardSummary,
    pub description: String,
    pub owner: PublicUser,
    /// Open posts about it on Discover.
    pub open_posts: i64,
}

/// Discover's Boards view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FindBoards {
    pub boards: Vec<ListedBoard>,
    /// Ranked for you (by your profile's vector or a search), rather than
    /// the most recently changed first.
    pub ranked: bool,
}
