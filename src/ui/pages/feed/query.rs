//! What Discover shows lives in the URL (`/discover?view=people&kind=…&q=…`):
//! posts or people, the kind, and the search text. So results are rendered
//! on the server, links to a search work, and the search form and kind
//! menu work before the wasm has loaded.

use std::fmt;

use crate::models::post::PostKind;

/// Posts, people (`api::people`), or your matches (`api::matching`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FeedView {
    #[default]
    Posts,
    People,
    Matches,
}

/// What the feed shows, as read from and written to the query string.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedQuery {
    pub view: FeedView,
    pub text: String,
    pub kind: Option<PostKind>,
}

impl FeedQuery {
    pub(super) fn with_kind(&self, kind: Option<PostKind>) -> Self {
        Self { kind, ..self.clone() }
    }

    /// The other view, keeping the kind and search.
    pub(super) fn with_view(&self, view: FeedView) -> Self {
        Self { view, ..self.clone() }
    }

    /// Searched for something, or narrowed to a kind.
    pub(super) fn is_filtered(&self) -> bool {
        !self.text.trim().is_empty() || self.kind.is_some()
    }
}

impl From<&str> for FeedQuery {
    fn from(query: &str) -> Self {
        let mut feed = FeedQuery::default();
        let mut after_text = false;
        for pair in query.split('&') {
            match pair.split_once('=') {
                // Browsers send spaces in form fields as `+`.
                Some(("q", text)) => {
                    feed.text = text.replace('+', " ");
                    after_text = true;
                    continue;
                }
                Some(("kind", kind)) => feed.kind = PostKind::from_slug(kind),
                Some(("view", "people")) => feed.view = FeedView::People,
                Some(("view", "matches")) => feed.view = FeedView::Matches,
                // The router percent-decodes the whole query before we see
                // it, so an `&` typed into the search box splits the text;
                // glue the pieces back on.
                _ if after_text => {
                    feed.text.push('&');
                    feed.text.push_str(&pair.replace('+', " "));
                    continue;
                }
                _ => {}
            }
            after_text = false;
        }
        feed
    }
}

impl fmt::Display for FeedQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut pairs = Vec::new();
        match self.view {
            FeedView::Posts => {}
            FeedView::People => pairs.push("view=people".to_owned()),
            FeedView::Matches => pairs.push("view=matches".to_owned()),
        }
        if let Some(kind) = self.kind {
            pairs.push(format!("kind={}", kind.slug()));
        }
        // Last, so an `&` in it can only swallow the end of the query.
        let text = self.text.trim();
        if !text.is_empty() {
            pairs.push(format!("q={text}"));
        }
        f.write_str(&pairs.join("&"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_round_trips() {
        let query = FeedQuery {
            view: FeedView::Posts,
            text: "rust audio".into(),
            kind: Some(PostKind::Game),
        };
        assert_eq!(query.to_string(), "kind=game&q=rust audio");
        assert_eq!(FeedQuery::from(query.to_string().as_str()), query);
        assert_eq!(FeedQuery::from(""), FeedQuery::default());

        let people = query.with_view(FeedView::People);
        assert_eq!(people.to_string(), "view=people&kind=game&q=rust audio");
        assert_eq!(FeedQuery::from(people.to_string().as_str()), people);
        assert!(!FeedQuery::default().with_view(FeedView::People).is_filtered());

        let matches = FeedQuery::default().with_view(FeedView::Matches);
        assert_eq!(matches.to_string(), "view=matches");
        assert_eq!(FeedQuery::from("view=matches"), matches);
    }

    #[test]
    fn query_reads_form_submissions() {
        let query = FeedQuery::from("q=rock+climbing&kind=nope");
        assert_eq!(query.text, "rock climbing");
        assert_eq!(query.kind, None);
    }

    #[test]
    fn query_keeps_ampersands_in_search_text() {
        assert_eq!(FeedQuery::from("kind=art&q=R&D lab").text, "R&D lab");
    }
}
