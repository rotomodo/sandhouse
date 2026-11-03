//! The blog (`/blog`): guides written for people searching the web, and
//! for answer engines to quote. The posts are kept on the server only
//! (`backend::blog`) and fetched (`api::blog`), so the native apps, which
//! have no blog, don't carry them. See `docs/guides/blog.md`.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// Who the posts are by, as their byline ("By the …"), feed and structured
/// data say.
pub const AUTHOR: &str = "SandHouse team";

/// A post as the blog's index lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlogPostInfo {
    /// Its address: `/blog/<slug>`.
    pub slug: String,
    pub title: String,
    /// One or two sentences, for the index, search results and link previews.
    pub description: String,
    pub published: NaiveDate,
    /// When it was last changed in a way worth telling readers.
    pub updated: Option<NaiveDate>,
}

impl BlogPostInfo {
    /// When it last changed: updated, or else published.
    pub fn changed(&self) -> NaiveDate {
        self.updated.unwrap_or(self.published)
    }
}

/// A post to read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlogPost {
    pub info: BlogPostInfo,
    /// Markdown, starting with its opening paragraph (the title is shown
    /// above it).
    pub body: String,
    /// Other posts to read next, newest first.
    pub more: Vec<BlogPostInfo>,
}
