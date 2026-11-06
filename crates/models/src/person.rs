//! Discover's People view: others whose profile is near yours (the same
//! vectors as the feed's ranking; see `backend::embed`), to message, friend
//! or invite onto a board.

use serde::{Deserialize, Serialize};

use super::{friend::Friendship, post::PostKind, user::PublicUser};

/// How many the People view shows at a time.
pub const PEOPLE_PAGE: i64 = 24;

/// Someone on the People view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub user: PublicUser,
    pub bio: Option<String>,
    /// What they said they're into, at sign-up (`user_interests`).
    pub kinds: Vec<PostKind>,
    pub tags: Vec<String>,
    /// How many open posts they have.
    pub open_posts: i64,
    /// Where you stand with them; `None` when signed out.
    pub friendship: Friendship,
}

/// The People view's list, and whether it's ranked for you (by your
/// profile's vector) or just the newest people, for someone with nothing to
/// rank by yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct People {
    pub people: Vec<Person>,
    pub ranked: bool,
}
