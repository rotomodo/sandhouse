//! What each Discover page is called: its title, heading, line under it and
//! description. A kind is a page worth finding in its own right ("Find
//! people to make a game with"), so each gets its own words rather than all
//! sharing the site's, which search engines would count as duplicates.

use super::{FeedQuery, FeedView};
use models::post::PostKind;
use crate::components::{DESCRIPTION, TAGLINE, TITLE};

pub(super) struct Heading {
    /// The tab's, and the search result's.
    pub title: String,
    /// The page's `<h1>`.
    pub h1: String,
    /// Under the heading, for those it's shown to.
    pub intro: String,
    pub description: String,
    /// A shared link's shorter preview (`PageMeta::share`).
    pub share: Option<(String, String)>,
}

/// The words for one kind of project.
struct KindWords {
    /// Discover's heading for its posts.
    heading: &'static str,
    /// The line under it, and the start of the description.
    intro: &'static str,
    /// What people into it are into, for the People view: "People into …".
    noun: &'static str,
}

/// Every kind, so a new one gets its words. Kinds that aren't offered
/// (`PostKind::OFFERED`) can't be picked from a URL, so theirs are plain.
fn words(kind: PostKind) -> KindWords {
    let (heading, intro, noun) = match kind {
        PostKind::Passion => (
            "Find people for your passion project",
            "Side projects people make for the love of it, looking for others to join in.",
            "passion projects",
        ),
        PostKind::Education => (
            "Find people to learn and teach with",
            "Study groups, courses and learning materials people are making together.",
            "learning together",
        ),
        PostKind::Research => (
            "Find research collaborators",
            "Research projects looking for people to read, experiment, write and review with.",
            "research",
        ),
        PostKind::Startup => (
            "Find co-founders and early teammates",
            "Startup ideas looking for people to build them with from the start.",
            "startups",
        ),
        PostKind::Game => (
            "Find people to make a game with",
            "Game projects looking for programmers, artists, writers, musicians and testers.",
            "making games",
        ),
        PostKind::Fandom => (
            "Find fans to make things with",
            "Fan fiction, fan art, wikis and other projects around the things people love.",
            "fandoms",
        ),
        PostKind::App => (
            "Find people to build an app with",
            "Apps and software projects looking for developers, designers and testers.",
            "building apps",
        ),
        PostKind::Other => (
            "More projects looking for collaborators",
            "Everything else people want to do together.",
            "all kinds of projects",
        ),
        PostKind::School => ("School projects", "School projects looking for people to join them.", "school projects"),
        PostKind::Art => ("Art projects", "Art projects looking for people to join them.", "art"),
        PostKind::Music => ("Music projects", "Music projects looking for people to join them.", "music"),
        PostKind::Travel => ("Trips", "Trips looking for people to go with.", "travel"),
        PostKind::Contract => ("Contract positions", "Paid work looking for people to do it.", "contract work"),
    };
    KindWords { heading, intro, noun }
}

pub(super) fn heading(query: &FeedQuery) -> Heading {
    if !query.text.trim().is_empty() {
        // Left out of results (see `Feed`), so it only needs to read right.
        return Heading {
            title: format!("{} · SandHouse", query.text.trim()),
            h1: format!("Results for “{}”", query.text.trim()),
            intro: String::new(),
            description: DESCRIPTION.to_owned(),
            share: None,
        };
    }
    match (query.view, query.kind.map(words)) {
        (FeedView::Posts, None) => Heading {
            title: TITLE.to_owned(),
            h1: TAGLINE.to_owned(),
            intro: "Post what you want to make, find people who want to make it too, and build it together on a shared board."
                .to_owned(),
            description: DESCRIPTION.to_owned(),
            share: Some(("SandHouse".to_owned(), TAGLINE.to_owned())),
        },
        (FeedView::Posts, Some(words)) => Heading {
            title: format!("{} · SandHouse", words.heading),
            h1: words.heading.to_owned(),
            intro: words.intro.to_owned(),
            description: format!("{} Find one to join on SandHouse, or post your own.", words.intro),
            share: None,
        },
        (FeedView::People, None) => Heading {
            title: "Find people to collaborate with · SandHouse".to_owned(),
            h1: "Find people to collaborate with".to_owned(),
            intro: "People on SandHouse looking for others to build with, and what they want to work on. Message them, or ask to team up."
                .to_owned(),
            description: "People on SandHouse looking for others to build things with: passion projects, research, startups, games and apps."
                .to_owned(),
            share: None,
        },
        // Boards have no kind (see `FeedView::has_kinds`).
        (FeedView::Boards, _) => Heading {
            title: "Find a board to join · SandHouse".to_owned(),
            h1: "Find a board to join".to_owned(),
            intro: "Public boards on SandHouse: projects, study groups and teams you can ask to join.".to_owned(),
            description: "Public boards on SandHouse: projects, study groups and teams working together. Ask to join one, or start your own."
                .to_owned(),
            share: None,
        },
        (FeedView::People, Some(words)) => Heading {
            title: format!("People into {} · SandHouse", words.noun),
            h1: format!("People into {}", words.noun),
            intro: format!("People on SandHouse into {}, looking for others to build things with.", words.noun),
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
            .flat_map(|kind| [FeedView::Posts, FeedView::People].map(|view| FeedQuery { view, kind, text: String::new() }))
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
