//! The feature pages (`/features`): what SandHouse does, one page per
//! feature, for people searching for a tool like it. Like the blog, they're
//! kept on the server only (`backend::features`) and fetched
//! (`api::features`), so the native apps, which don't have them, don't
//! carry them. See `docs/guides/feature-pages.md`.

use serde::{Deserialize, Serialize};

/// A feature as the index lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeatureInfo {
    /// Its address: `/features/<slug>`.
    pub slug: String,
    /// What the feature is called, for the index's cards and the links
    /// between pages ("Diagrams").
    pub name: String,
    /// The phrase people search for: the tab's and search result's title.
    pub title: String,
    /// One or two sentences, for the index, search results and link previews.
    pub description: String,
}

/// A question and its answer, shown under a feature and given to search
/// engines as an FAQ.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    /// Plain text.
    pub answer: String,
}

/// A feature's page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub info: FeatureInfo,
    /// The page's `<h1>`.
    pub heading: String,
    /// The line under it.
    pub lead: String,
    /// schema.org's `applicationCategory` for it ("DesignApplication").
    pub category: String,
    /// Markdown, from its first `##` section.
    pub body: String,
    pub questions: Vec<Question>,
    /// The features before and after it, in the index's order.
    pub previous: Option<FeatureInfo>,
    pub next: Option<FeatureInfo>,
}
