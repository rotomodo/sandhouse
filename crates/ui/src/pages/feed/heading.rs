//! What each Discover page is called: its title, heading and description.
//! A kind is a page worth finding in its own right ("Find people to make a
//! game with"), so each gets its own words rather than all sharing the
//! site's, which search engines would count as duplicates.

use super::{FeedQuery, FeedView};
use crate::components::{DESCRIPTION, TAGLINE, TITLE};
use models::post::PostKind;

pub(super) struct Heading {
    /// The tab's, and the search result's.
    pub title: String,
    /// The page's `<h1>`.
    pub h1: String,
    pub description: String,
    /// A shared link's shorter preview (`PageMeta::share`).
    pub share: Option<(String, String)>,
}

/// The words for one kind of project.
struct KindWords {
    /// Discover's heading for its posts, and the start of their description.
    heading: &'static str,
    /// What people into it are into, for the People view: "People into …".
    noun: &'static str,
}

/// Every kind, so a new one gets its words. Kinds that aren't offered
/// (`PostKind::OFFERED`) can't be picked from a URL, so theirs are plain.
fn words(kind: PostKind) -> KindWords {
    let (heading, noun) = match kind {
        PostKind::Passion => ("Find people for your side project", "passion projects"),
        PostKind::Education => ("Find people to study with or teach", "learning together"),
        PostKind::Research => ("Find research collaborators", "research"),
        PostKind::Startup => ("Find co-founders and early teammates", "startups"),
        PostKind::Game => ("Find people to make a game with", "making games"),
        PostKind::Fandom => ("Find fans to make things with", "fandoms"),
        PostKind::App => ("Find people to build an app with", "building apps"),
        PostKind::Other => ("More projects looking for collaborators", "all kinds of projects"),
        PostKind::School => ("School projects", "school projects"),
        PostKind::Art => ("Art projects", "art"),
        PostKind::Music => ("Music projects", "music"),
        PostKind::Travel => ("Trips", "travel"),
        PostKind::Contract => ("Contract positions", "contract work"),
    };
    KindWords { heading, noun }
}

pub(super) fn heading(query: &FeedQuery) -> Heading {
    if !query.text.trim().is_empty() {
        // Left out of results (see `Feed`), so it only needs to read right.
        return Heading {
            title: format!("{} · SandHouse", query.text.trim()),
            h1: format!("Results for “{}”", query.text.trim()),
            description: DESCRIPTION.to_owned(),
            share: None,
        };
    }
    match (query.view, query.kind.map(words)) {
        (FeedView::Posts, None) => Heading {
            title: TITLE.to_owned(),
            h1: TAGLINE.to_owned(),
            description: DESCRIPTION.to_owned(),
            share: Some(("SandHouse".to_owned(), TAGLINE.to_owned())),
        },
        (FeedView::Posts, Some(words)) => Heading {
            title: format!("{} · SandHouse", words.heading),
            h1: words.heading.to_owned(),
            description: format!("{} on SandHouse: browse posts about {}, or post your own.", words.heading, words.noun),
            share: None,
        },
        (FeedView::People, None) => Heading {
            title: "Find people to collaborate with · SandHouse".to_owned(),
            h1: "Find people to collaborate with".to_owned(),
            description: "People on SandHouse looking for others to build things with: passion projects, research, startups, games and apps."
                .to_owned(),
            share: None,
        },
        // Boards have no kind (see `FeedView::has_kinds`).
        (FeedView::Boards, _) => Heading {
            title: "Find a board to join · SandHouse".to_owned(),
            h1: "Find a board to join".to_owned(),
            description: "Public boards on SandHouse: projects, study groups and teams working together. Ask to join one, or start your own."
                .to_owned(),
            share: None,
        },
        (FeedView::People, Some(words)) => Heading {
            title: format!("People into {} · SandHouse", words.noun),
            h1: format!("People into {}", words.noun),
            description: format!("People on SandHouse into {}, looking for others to build things with. Message them, or invite them to a board.", words.noun),
            share: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::DESCRIPTION_CHARS;

    fn all() -> Vec<FeedQuery> {
        let kinds = std::iter::once(None).chain(PostKind::OFFERED.into_iter().map(Some));
        kinds
            .flat_map(|kind| {
                [FeedView::Posts, FeedView::People].map(|view| FeedQuery { view, kind, ..Default::default() })
            })
            .chain(std::iter::once(FeedQuery { view: FeedView::Boards, ..Default::default() }))
            .collect()
    }

    #[test]
    fn every_page_has_its_own_title_and_a_description_that_fits() {
        let mut titles = std::collections::HashSet::new();
        for query in all() {
            let heading = heading(&query);
            assert!(titles.insert(heading.title.clone()), "two pages called {}", heading.title);
            let chars = heading.description.chars().count();
            assert!(chars <= DESCRIPTION_CHARS, "{query}: {chars} characters");
        }
    }

    #[test]
    fn discover_is_the_site_and_shares_as_the_tagline() {
        let home = heading(&FeedQuery::default());
        assert_eq!(home.title, TITLE);
        assert_eq!(home.description, DESCRIPTION);
        assert_eq!(home.share, Some(("SandHouse".to_owned(), TAGLINE.to_owned())));
    }
}
