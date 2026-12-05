//! What Discover shows lives in the URL (`/discover?view=people&kind=…&q=…`):
//! posts, people or boards, the posts' order, the kind, and the search
//! text. So results are rendered
//! on the server, links to a search work, and the search form and kind
//! menu work before the wasm has loaded.

use std::fmt;

use models::{discovery::PostSort, post::PostKind};

/// Posts, people (`api::people::find_people`) or boards
/// (`api::people::find_boards`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FeedView {
    #[default]
    Posts,
    People,
    Boards,
}

impl FeedView {
    /// Boards have no kind, so their view has no kind menu and ignores one.
    pub fn has_kinds(self) -> bool {
        self != FeedView::Boards
    }
}

/// What the feed shows, as read from and written to the query string.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedQuery {
    pub view: FeedView,
    /// Posts only: People and Boards have their own order.
    pub sort: PostSort,
    pub text: String,
    pub kind: Option<PostKind>,
}

impl FeedQuery {
    pub(super) fn with_kind(&self, kind: Option<PostKind>) -> Self {
        Self { kind, ..self.clone() }
    }

    pub(super) fn with_sort(&self, sort: PostSort) -> Self {
        Self { sort, ..self.clone() }
    }

    /// Another view, keeping the search, the kind where it has kinds, and
    /// the order on Posts.
    pub(super) fn with_view(&self, view: FeedView) -> Self {
        Self {
            view,
            sort: if view == FeedView::Posts { self.sort } else { PostSort::default() },
            kind: self.kind.filter(|_| view.has_kinds()),
            ..self.clone()
        }
    }

    /// Searched for something, or narrowed to a kind.
    pub(super) fn is_filtered(&self) -> bool {
        !self.text.trim().is_empty() || self.kind.is_some()
    }

    /// What's searched for, trimmed; `None` for no search.
    pub(super) fn search(&self) -> Option<String> {
        Some(self.text.trim().to_owned()).filter(|text| !text.is_empty())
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
                Some(("sort", sort)) => feed.sort = PostSort::from_slug(sort).unwrap_or_default(),
                // `matches` was the view Find people replaced.
                Some(("view", "people" | "matches")) => feed.view = FeedView::People,
                Some(("view", "boards")) => feed.view = FeedView::Boards,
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
        if !feed.view.has_kinds() {
            feed.kind = None;
        }
        if feed.view != FeedView::Posts {
            feed.sort = PostSort::default();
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
            FeedView::Boards => pairs.push("view=boards".to_owned()),
        }
        if self.sort != PostSort::default() {
            pairs.push(format!("sort={}", self.sort.slug()));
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
            sort: PostSort::New,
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

        // Boards have no kind: switching drops it, and a link's is ignored.
        let boards = people.with_view(FeedView::Boards);
        assert_eq!(boards.to_string(), "view=boards&q=rust audio");
        assert_eq!(FeedQuery::from(boards.to_string().as_str()), boards);
        assert_eq!(FeedQuery::from("view=boards&kind=game").kind, None);

        // The order is the posts': written but for New, dropped elsewhere.
        let hot = query.with_sort(PostSort::Hot);
        assert_eq!(hot.to_string(), "sort=hot&kind=game&q=rust audio");
        assert_eq!(FeedQuery::from(hot.to_string().as_str()), hot);
        assert_eq!(hot.with_view(FeedView::People).sort, PostSort::New);
        assert_eq!(FeedQuery::from("view=people&sort=hot").sort, PostSort::New);
        assert_eq!(FeedQuery::from("sort=nope").sort, PostSort::New);

        // Old links to Your matches land on Find people.
        assert_eq!(FeedQuery::from("view=matches"), FeedQuery::default().with_view(FeedView::People));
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
