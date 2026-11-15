//! The blog's posts (`models::blog`): guides for people searching the web
//! and for answer engines to quote, each a Markdown file beside this one,
//! listed in `POSTS`. Only the server has them; the pages fetch them
//! (`api::blog`), so the wasm bundle doesn't grow with every post and the
//! native apps, which have no blog, don't carry them.
//!
//! How to write one, and what to check: `docs/guides/blog.md`.

use chrono::NaiveDate;

use models::blog::{BlogPost, BlogPostInfo};

/// How many other posts a post suggests reading next.
const MORE: usize = 3;

/// One post.
struct Post {
    /// Its address: `/blog/<slug>`. Never change it once published.
    slug: &'static str,
    /// The main phrase people search for, in about 60 characters.
    title: &'static str,
    /// Who wrote it, by full name: Alfred Ricker, Ethan Schnittert or Ray
    /// Malgioglio.
    author: &'static str,
    /// What the reader gets, in at most 155 characters (`DESCRIPTION_CHARS`).
    description: &'static str,
    /// `YYYY-MM-DD`.
    published: &'static str,
    /// `YYYY-MM-DD`, once it's been revised in a way worth telling readers.
    updated: Option<&'static str>,
    /// Markdown, starting with the opening paragraph: the title is shown
    /// above it.
    body: &'static str,
}

/// Every post, newest first.
const POSTS: &[Post] = &[
    Post {
        slug: "find-teammates",
        title: "How to find teammates for a project",
        author: "Ray Malgioglio",
        description: "A film, an app, a startup, a podcast. Know what you're missing, where to look for teammates, and how to pick people who'll stay.",
        published: "2026-11-09",
        updated: None,
        body: include_str!("find-teammates.md"),
    },
    Post {
        slug: "two-way-matching",
        title: "How we match",
        author: "Ray Malgioglio",
        description: "Most teammate tools show you people like you. A project needs people who complete you. How SandHouse scores a match in both directions.",
        published: "2026-11-09",
        updated: None,
        body: include_str!("two-way-matching.md"),
    },
    Post {
        slug: "find-collaborators-for-a-side-project",
        title: "How to find collaborators for a side project",
        author: "Alfred Ricker",
        description: "Where to find collaborators for a side project, how to write a pitch people answer, run a trial task, agree on credit early, and keep momentum going.",
        published: "2026-11-02",
        updated: None,
        body: include_str!("find-collaborators-for-a-side-project.md"),
    },
    Post {
        slug: "how-to-find-a-cofounder",
        title: "How to find a cofounder (technical or non-technical)",
        author: "Ray Malgioglio",
        description: "Find a cofounder in four steps: know what you bring and need, look in the right places, test fit on a real project, and agree on equity early.",
        published: "2026-11-02",
        updated: None,
        body: include_str!("how-to-find-a-cofounder.md"),
    },
    Post {
        slug: "write-a-latex-paper-with-coauthors",
        title: "How to write a LaTeX paper with co-authors",
        author: "Alfred Ricker",
        description: "Share one source, split files per section, use one .bib with agreed keys, compile often and check before you submit. A practical guide for co-authors.",
        published: "2026-11-02",
        updated: None,
        body: include_str!("write-a-latex-paper-with-coauthors.md"),
    },
    Post {
        slug: "connect-ai-assistant-to-your-project-with-mcp",
        title: "How to connect Claude or ChatGPT to your project with MCP",
        author: "Ethan Schnittert",
        description: "Connect Claude, ChatGPT, Codex, Cursor or OpenCode to your team's notes, todos and flash cards with MCP. What it does, what to check, how to set up.",
        published: "2026-11-02",
        updated: None,
        body: include_str!("connect-ai-assistant-to-your-project-with-mcp.md"),
    },
];

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a post's dates are YYYY-MM-DD (checked by the tests)")
}

impl Post {
    fn info(&self) -> BlogPostInfo {
        BlogPostInfo {
            slug: self.slug.to_owned(),
            title: self.title.to_owned(),
            author: self.author.to_owned(),
            description: self.description.to_owned(),
            published: date(self.published),
            updated: self.updated.map(date),
        }
    }
}

/// Every post, newest first.
pub fn posts() -> Vec<BlogPostInfo> {
    POSTS.iter().map(Post::info).collect()
}

/// The post at `/blog/<slug>`, if there is one, with a few others to read
/// next: the newer ones before it first, then the older ones after it.
pub fn post(slug: &str) -> Option<BlogPost> {
    let at = POSTS.iter().position(|post| post.slug == slug)?;
    let others = POSTS[at + 1..].iter().chain(POSTS[..at].iter().rev());
    Some(BlogPost {
        info: POSTS[at].info(),
        body: POSTS[at].body.to_owned(),
        more: others.take(MORE).map(Post::info).collect(),
    })
}

/// Each post's Markdown, for checks that need the site's addresses too
/// (its links go somewhere: `src/site` in the app).
pub fn bodies() -> impl Iterator<Item = (&'static str, &'static str)> {
    POSTS.iter().map(|post| (post.slug, post.body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posts_have_unique_addresses_and_valid_dates_newest_first() {
        let mut slugs: Vec<&str> = POSTS.iter().map(|post| post.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), POSTS.len(), "slugs are unique");
        for post in POSTS {
            assert!(
                post.slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{}: a slug is lowercase words and hyphens",
                post.slug
            );
            let info = post.info();
            assert!(
                info.updated.is_none_or(|updated| updated > info.published),
                "{}: updated after published",
                post.slug
            );
        }
        let published: Vec<NaiveDate> = POSTS.iter().map(|post| date(post.published)).collect();
        assert!(published.windows(2).all(|pair| pair[0] >= pair[1]), "newest first");
    }

    #[test]
    fn posts_fit_search_results_and_start_below_their_title() {
        for post in POSTS {
            let description = post.description.chars().count();
            assert!((50..=155).contains(&description), "{}: description is {description} characters", post.slug);
            assert!(post.title.chars().count() <= 70, "{}: title is too long for results", post.slug);
            let body = post.body.trim_start();
            assert!(!body.starts_with('#'), "{}: open with a paragraph; the title is shown already", post.slug);
            assert!(!body.contains("\n# "), "{}: no second title; sections are ##", post.slug);
        }
    }

    #[test]
    fn a_post_suggests_others_but_not_itself() {
        let first = post(POSTS[0].slug).unwrap();
        assert_eq!(first.info.slug, POSTS[0].slug);
        assert!(first.more.iter().all(|other| other.slug != first.info.slug));
        assert_eq!(first.more.len(), MORE.min(POSTS.len() - 1));
        assert!(post("no-such-post").is_none());
    }
}
