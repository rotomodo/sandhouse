//! `/docs` and `/docs/<article>`: the help centre, articles on how to use
//! SandHouse, for anyone, signed in or not. Each article is a Markdown file
//! beside this one, listed in `ARTICLES`; they link to each other with
//! `[[Article title]]`, as wiki pages do, and read like a wiki (the
//! `wr-*` reader from `public_wiki`), with every article down the side.
//!
//! When a change makes an article wrong (a renamed button, a new setting),
//! fix the article in the same change.

use dioxus::prelude::*;

use crate::{
    models::wiki::{self, Heading},
    ui::{
        Route, address,
        components::{
            Footer, Missing, PageMeta, TopBar,
            icon::{self, Icon},
            markdown::WikiMarkdown,
        },
        pages::public_wiki::{FOLLOW_JS, Toc},
    },
};

/// One help article.
#[derive(Clone, Copy, PartialEq)]
struct Article {
    /// Its address: `/docs/<slug>`.
    slug: &'static str,
    title: &'static str,
    /// One line for the index and for link previews.
    summary: &'static str,
    section: Section,
    /// Markdown, starting with `##` sections (the title is shown above it).
    body: &'static str,
}

/// How the articles are grouped, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Start,
    Spaces,
    Assistants,
    Account,
}

impl Section {
    const ALL: [Section; 4] = [Section::Start, Section::Spaces, Section::Assistants, Section::Account];

    fn label(self) -> &'static str {
        match self {
            Section::Start => "Getting started",
            Section::Spaces => "Spaces",
            Section::Assistants => "AI assistants",
            Section::Account => "Account",
        }
    }
}

/// Every article, in reading order (sections in `Section::ALL` order).
const ARTICLES: &[Article] = &[
    Article {
        slug: "getting-started",
        title: "Getting started",
        summary: "What SandHouse is, and your first few minutes: an account, Discover, and your first board.",
        section: Section::Start,
        body: include_str!("getting-started.md"),
    },
    Article {
        slug: "boards",
        title: "Boards",
        summary: "Make a board, decide who can find and join it, and use its channels, meetings and trash.",
        section: Section::Start,
        body: include_str!("boards.md"),
    },
    Article {
        slug: "roles",
        title: "Roles and permissions",
        summary: "What viewers, collaborators, editors, admins and owners can do, and making roles of your own.",
        section: Section::Start,
        body: include_str!("roles.md"),
    },
    Article {
        slug: "spaces",
        title: "Spaces",
        summary: "The six kinds of space a board can hold, and adding, arranging and trashing them.",
        section: Section::Spaces,
        body: include_str!("spaces.md"),
    },
    Article {
        slug: "pages-and-wikis",
        title: "Pages and wikis",
        summary: "Write notes and docs in Markdown, link wiki pages together, and publish a wiki.",
        section: Section::Spaces,
        body: include_str!("pages-and-wikis.md"),
    },
    Article {
        slug: "todo-boards",
        title: "Todo boards",
        summary: "Track work items: states, priorities, who's on it, and when it's due, as a list or a kanban.",
        section: Section::Spaces,
        body: include_str!("todo-boards.md"),
    },
    Article {
        slug: "study",
        title: "Study spaces",
        summary: "Flash card decks to learn from together, with study sessions and quizzes.",
        section: Section::Spaces,
        body: include_str!("study.md"),
    },
    Article {
        slug: "diagrams",
        title: "Diagrams",
        summary: "Draw flowcharts, maps and architecture sketches together: boxes, arrows and labels.",
        section: Section::Spaces,
        body: include_str!("diagrams.md"),
    },
    Article {
        slug: "custom-apps",
        title: "Custom apps",
        summary: "Give a board a small app of its own, written in HTML by you or an AI assistant.",
        section: Section::Spaces,
        body: include_str!("custom-apps.md"),
    },
    Article {
        slug: "connect-an-assistant",
        title: "Connect an AI assistant",
        summary: "Set up Claude, ChatGPT, Codex, Cursor or OpenCode to read and write in your boards over MCP.",
        section: Section::Assistants,
        body: include_str!("connect-an-assistant.md"),
    },
    Article {
        slug: "assistant-access",
        title: "What assistants can do",
        summary: "How the board's setting, your role and your connection decide what an assistant may change.",
        section: Section::Assistants,
        body: include_str!("assistant-access.md"),
    },
    Article {
        slug: "account",
        title: "Your account",
        summary: "Your profile, sign-in, access tokens and connected apps, and deleting your account.",
        section: Section::Account,
        body: include_str!("account.md"),
    },
];

/// Every article's slug, for the sitemap.
pub(crate) fn slugs() -> impl Iterator<Item = &'static str> {
    ARTICLES.iter().map(|article| article.slug)
}

fn find(slug: &str) -> Option<&'static Article> {
    ARTICLES.iter().find(|article| article.slug == slug)
}

/// Where `[[Article title]]` goes: every article, by title and by slug.
fn links() -> Vec<(String, String)> {
    ARTICLES
        .iter()
        .flat_map(|article| {
            let to = Route::DocsArticle { slug: article.slug.to_owned() }.to_string();
            [(wiki::title_key(article.title), to.clone()), (wiki::title_key(article.slug), to)]
        })
        .collect()
}

/// `/docs`: every article, by section.
#[component]
pub fn Docs() -> Element {
    rsx! {
        PageMeta {
            title: "Help · SandHouse",
            description: "How to use SandHouse: boards, spaces, roles, and connecting AI assistants.",
            path: address(&Route::Docs {}),
        }
        TopBar {}
        main { class: "docs-index",
            header { class: "docs-index-head",
                h1 { "SandHouse help" }
                p { "How boards, spaces and roles work, and how to connect an AI assistant to your boards. New here? Start with "
                    Link { to: Route::DocsArticle { slug: "getting-started".into() }, "Getting started" }
                    "."
                }
            }
            for section in Section::ALL {
                section { class: "docs-section", key: "{section.label()}",
                    h2 { "{section.label()}" }
                    ul { class: "docs-cards",
                        for article in ARTICLES.iter().filter(|article| article.section == section) {
                            li { key: "{article.slug}",
                                Link { class: "docs-card", to: Route::DocsArticle { slug: article.slug.to_owned() },
                                    span { class: "docs-card-title", "{article.title}" }
                                    span { class: "docs-card-summary", "{article.summary}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        Footer {}
    }
}

/// `/docs/<slug>`: one article, read like a wiki page.
#[component]
pub fn DocsArticle(slug: String) -> Element {
    let Some(article) = find(&slug) else {
        return rsx! {
            Missing { title: "Not found · SandHouse help" }
            TopBar {}
            main { class: "docs-index",
                h1 { "No such article" }
                p { "It may have moved. "
                    Link { to: Route::Docs {}, "See every article" }
                    "."
                }
            }
            Footer {}
        };
    };
    let headings: Vec<Heading> = wiki::headings(article.body).into_iter().filter(|h| h.level <= 3).collect();
    let has_toc = headings.len() > 1;
    let at = ARTICLES.iter().position(|a| a.slug == article.slug).unwrap_or(0);
    let prev = at.checked_sub(1).and_then(|i| ARTICLES.get(i));
    let next = ARTICLES.get(at + 1);

    // Links inside the article go through the router, and "On this page"
    // scrolls, as in a wiki.
    use_effect(move || {
        spawn(async move {
            let mut follow = document::eval(FOLLOW_JS);
            if follow.send(("docs-reader",)).is_err() {
                return;
            }
            while let Ok(href) = follow.recv::<String>().await {
                match href.parse::<Route>() {
                    Ok(route) => {
                        navigator().push(route);
                    }
                    Err(_) => {
                        document::eval(&format!("location.href = {href:?};"));
                    }
                }
            }
        });
    });

    rsx! {
        PageMeta {
            title: "{article.title} · SandHouse help",
            description: article.summary,
            path: address(&Route::DocsArticle { slug: article.slug.to_owned() }),
            kind: "article",
        }
        TopBar {}
        main { class: "wr-public docs-article",
            div { class: "wr", id: "docs-reader",
                div { class: if has_toc { "wr-grid wr-has-toc" } else { "wr-grid" },
                    nav { class: "wr-side wr-side-nav", "aria-label": "Help articles",
                        Contents { current: article.slug }
                    }
                    article { class: "wr-article",
                        details { class: if has_toc { "wr-fold" } else { "wr-fold wr-fold-nav-only" },
                            summary { class: "wr-fold-summary",
                                Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                                if has_toc { "Articles and contents" } else { "Articles" }
                            }
                            div { class: "wr-fold-body",
                                div { class: "wr-fold-nav",
                                    Contents { current: article.slug }
                                }
                                if has_toc {
                                    div { class: "wr-fold-toc",
                                        p { class: "wr-side-head", "On this page" }
                                        Toc { headings: headings.clone() }
                                    }
                                }
                            }
                        }
                        p { class: "docs-crumb",
                            Link { to: Route::Docs {}, "Help" }
                            " / {article.section.label()}"
                        }
                        h1 { class: "wr-title", "{article.title}" }
                        div { class: "wr-body",
                            WikiMarkdown { source: article.body, links: links() }
                        }
                        nav { class: "wr-pager", "aria-label": "Previous and next articles",
                            if let Some(prev) = prev {
                                Link { class: "wr-pager-link wr-pager-prev", to: Route::DocsArticle { slug: prev.slug.to_owned() }, rel: "prev",
                                    span { class: "wr-pager-dir", "Previous" }
                                    span { class: "wr-pager-title", "{prev.title}" }
                                }
                            }
                            if let Some(next) = next {
                                Link { class: "wr-pager-link wr-pager-next", to: Route::DocsArticle { slug: next.slug.to_owned() }, rel: "next",
                                    span { class: "wr-pager-dir", "Next" }
                                    span { class: "wr-pager-title", "{next.title}" }
                                }
                            }
                        }
                    }
                    if has_toc {
                        aside { class: "wr-side wr-side-toc", "aria-label": "On this page",
                            p { class: "wr-side-head", "On this page" }
                            Toc { headings }
                        }
                    }
                }
            }
        }
        Footer {}
    }
}

/// Every article by section, with the one open marked.
#[component]
fn Contents(current: &'static str) -> Element {
    rsx! {
        for section in Section::ALL {
            div { class: "docs-nav-section", key: "{section.label()}",
                p { class: "wr-side-head", "{section.label()}" }
                ul { class: "wr-tree",
                    for article in ARTICLES.iter().filter(|article| article.section == section) {
                        li { key: "{article.slug}",
                            Link {
                                class: if article.slug == current { "wr-tree-link wr-here" } else { "wr-tree-link" },
                                to: Route::DocsArticle { slug: article.slug.to_owned() },
                                "aria-current": if article.slug == current { "page" },
                                span { class: "wr-tree-title", "{article.title}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_unique_and_sections_in_order() {
        let mut slugs: Vec<&str> = ARTICLES.iter().map(|a| a.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), ARTICLES.len());
        let order: Vec<usize> = ARTICLES.iter().map(|a| Section::ALL.iter().position(|s| *s == a.section).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]), "articles grouped by section, in order");
    }

    #[test]
    fn articles_start_below_the_title_and_their_links_go_somewhere() {
        let known: Vec<String> = links().into_iter().map(|(key, _)| key).collect();
        for article in ARTICLES {
            assert!(!article.body.trim_start().starts_with("# "), "{}: the title is shown already; start with ##", article.slug);
            // Every [[link]] names an article.
            for piece in article.body.split("[[").skip(1) {
                let target = piece.split("]]").next().unwrap().split('|').next().unwrap();
                assert!(known.contains(&wiki::title_key(target)), "{}: [[{target}]] isn't an article", article.slug);
            }
        }
    }
}
