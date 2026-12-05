//! What the discovery endpoints return beyond posts.

use serde::{Deserialize, Serialize};

use super::{board::BoardSummary, post::Post, slug::slug_enum, user::PublicUser};

slug_enum! {
    /// How Discover orders posts when nothing's searched for (a search is
    /// best match first). In its URL as `sort=`, but for `New`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum PostSort {
        #[default]
        New = "new" { label: "New" },
        /// Liked and answered lately (`api::posts::hot_posts`).
        Hot = "hot" { label: "Hot" },
        /// Near what you're into (`api::posts::recommended_posts`); the
        /// newest, signed out.
        Recommended = "recommended" { label: "Recommended" },
    }
}

/// The first page of Discover sorted `Recommended` (see
/// `api::posts::recommended_posts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecommendedPosts {
    pub posts: Vec<Post>,
    /// Picked from anywhere in the feed by what you're into, rather than
    /// the newest few. "Show more" then starts again from the newest,
    /// skipping these.
    pub ranked: bool,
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
