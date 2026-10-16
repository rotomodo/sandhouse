//! The feed as you last left it, kept by the shell while you're on other
//! pages, so Back to the feed shows the same posts, as many as you'd loaded,
//! scrolled to where you were (see `PostList`). Only the last feed is kept,
//! and only Back uses it: following a link to the feed loads it fresh.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::FeedQuery;
use crate::models::post::Post;

/// One feed's posts and where "Show more" was up to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedFeed {
    pub query: FeedQuery,
    pub first: Vec<Post>,
    /// See `RecommendedPosts::ranked`.
    pub ranked: bool,
    pub more: Vec<Post>,
    pub cursor: Option<DateTime<Utc>>,
    pub exhausted: bool,
}

impl SavedFeed {
    fn posts_mut(&mut self) -> impl Iterator<Item = &mut Post> {
        self.first.iter_mut().chain(self.more.iter_mut())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FeedMemory {
    saved: Signal<Option<SavedFeed>>,
    /// A post just made, to show on top of the next fresh feed even where
    /// the ranking leaves your own posts out.
    just_posted: Signal<Option<Post>>,
}

impl FeedMemory {
    /// What's kept for `query`, if anything.
    pub fn kept(self, query: &FeedQuery) -> Option<SavedFeed> {
        self.saved.peek().as_ref().filter(|saved| saved.query == *query).cloned()
    }

    pub fn keep(self, feed: SavedFeed) {
        let mut saved = self.saved;
        saved.set(Some(feed));
    }

    /// A post changed elsewhere (liked, commented on): the kept copy follows.
    pub fn update_post(self, id: Uuid, change: impl Fn(&mut Post)) {
        let mut saved = self.saved;
        if let Some(feed) = saved.write().as_mut() {
            feed.posts_mut().filter(|post| post.id == id).for_each(change);
        }
    }

    /// After posting: forget the old feed and put the new post on top of
    /// the next one.
    pub fn posted(self, post: Post) {
        let (mut saved, mut just_posted) = (self.saved, self.just_posted);
        saved.set(None);
        just_posted.set(Some(post));
    }

    /// The post `posted` left, until `shown_just_posted`.
    pub fn just_posted(self) -> Option<Post> {
        self.just_posted.peek().clone()
    }

    pub fn shown_just_posted(self) {
        let mut just_posted = self.just_posted;
        just_posted.set(None);
    }
}

/// Provided by the shell, which outlives the feed.
pub(crate) fn provide_feed_memory() {
    use_context_provider(|| FeedMemory { saved: Signal::new(None), just_posted: Signal::new(None) });
}

pub(crate) fn use_feed_memory() -> FeedMemory {
    use_context()
}
