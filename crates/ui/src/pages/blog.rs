//! `/blog` and `/blog/<slug>`: guides for people searching the web, and
//! for answer engines to quote (`models::blog`). The posts are on the
//! server only (`backend::blog`), fetched like any page's data, and the
//! pages are server-rendered, so crawlers that don't run scripts read them
//! whole.
//!
//! The blog is for the website. In the native apps these addresses are
//! "not found" and nothing links to them (the footer leaves the link out),
//! so the apps carry neither the posts nor these pages.
//!
//! How to add a post: `docs/guides/blog.md`.

#[cfg(feature = "native")]
use dioxus::prelude::*;

#[cfg(not(feature = "native"))]
pub use web::{Blog, BlogArticle};

#[cfg(feature = "native")]
#[component]
pub fn Blog() -> Element {
    rsx! { super::NotFound { segments: vec!["blog".to_owned()] } }
}

#[cfg(feature = "native")]
#[component]
pub fn BlogArticle(slug: String) -> Element {
    rsx! { super::NotFound { segments: vec!["blog".to_owned(), slug] } }
}

#[cfg(not(feature = "native"))]
mod web {
    use chrono::NaiveDate;
    use dioxus::prelude::*;

    use models::blog::{AUTHOR, BlogPostInfo};

    use crate::{
        Route, address,
        components::{
            BLOG_DESCRIPTION, BlogData, BlogPostData, Footer, LoadError, Loading, Missing, PageMeta, TopBar,
            markdown::WikiMarkdown,
        },
    };

    /// Where feed readers find new posts (`src/site/seo.rs`, in the app).
    const FEED: &str = "/blog/feed.xml";

    /// A date as readers see it, the same on the server as in the browser.
    fn day(date: NaiveDate) -> String {
        date.format("%B %-d, %Y").to_string()
    }

    /// `<time>`'s machine-readable value.
    fn iso(date: NaiveDate) -> String {
        date.format("%Y-%m-%d").to_string()
    }

    /// The feed's link, for readers and crawlers that look for one.
    #[component]
    fn FeedLink() -> Element {
        rsx! {
            document::Link { rel: "alternate", r#type: "application/atom+xml", title: "SandHouse blog", href: FEED }
        }
    }

    /// `/blog`: every post, newest first.
    #[component]
    pub fn Blog() -> Element {
        let loaded = use_server_future(api::blog::blog_posts)?;
        let body = match &*loaded.read() {
            None => rsx! { Loading {} },
            Some(Err(err)) => rsx! { LoadError { what: "load the blog", err: err.to_string() } },
            Some(Ok(posts)) => rsx! {
                BlogData { posts: posts.clone() }
                ul { class: "blog-list",
                    for post in posts.iter() {
                        li { key: "{post.slug}", PostCard { post: post.clone(), heading: true } }
                    }
                }
            },
        };
        rsx! {
            PageMeta { title: "Blog · SandHouse", description: BLOG_DESCRIPTION, path: address(&Route::Blog {}) }
            FeedLink {}
            TopBar {}
            main { class: "blog-index",
                header { class: "blog-index-head",
                    h1 { "The SandHouse blog" }
                    p { "Guides to finding the people for your project, and to working on it together once you have them. For how SandHouse itself works, see "
                        Link { to: Route::Docs {}, "the help centre" }
                        "."
                    }
                }
                {body}
            }
            Footer {}
        }
    }

    /// A post in a list: its title, what it's about, and when.
    #[component]
    fn PostCard(post: BlogPostInfo, heading: bool) -> Element {
        let to = Route::BlogArticle { slug: post.slug.clone() };
        rsx! {
            article { class: "blog-card",
                if heading {
                    h2 { class: "blog-card-title", Link { to, "{post.title}" } }
                } else {
                    h3 { class: "blog-card-title", Link { to, "{post.title}" } }
                }
                p { class: "blog-card-summary", "{post.description}" }
                time { class: "blog-card-date", datetime: iso(post.published), "{day(post.published)}" }
            }
        }
    }

    /// `/blog/<slug>`: one post.
    #[component]
    pub fn BlogArticle(slug: String) -> Element {
        let loaded = use_server_future(use_reactive!(|slug| api::blog::blog_post(slug)))?;
        let body = match &*loaded.read() {
            None => rsx! { Loading {} },
            Some(Err(err)) => rsx! { LoadError { what: "open this post", err: err.to_string() } },
            Some(Ok(None)) => rsx! {
                Missing { title: "Not found · SandHouse blog" }
                div { class: "blog-missing",
                    h1 { "No such post" }
                    p { "It may have moved. "
                        Link { to: Route::Blog {}, "See every post" }
                        "."
                    }
                }
            },
            Some(Ok(Some(post))) => {
                let info = &post.info;
                rsx! {
                    PageMeta {
                        title: "{info.title} · SandHouse",
                        description: info.description.clone(),
                        path: address(&Route::BlogArticle { slug: info.slug.clone() }),
                        kind: "article",
                    }
                    document::Meta { property: "article:published_time", content: iso(info.published) }
                    document::Meta { property: "article:modified_time", content: iso(info.changed()) }
                    BlogPostData { post: info.clone() }
                    article { class: "blog-post",
                        header { class: "blog-post-head",
                            p { class: "blog-crumb", Link { to: Route::Blog {}, "Blog" } }
                            h1 { class: "blog-title", "{info.title}" }
                            p { class: "blog-byline",
                                "By the {AUTHOR} · "
                                time { datetime: iso(info.published), "{day(info.published)}" }
                                if let Some(updated) = info.updated {
                                    " · Updated "
                                    time { datetime: iso(updated), "{day(updated)}" }
                                }
                            }
                        }
                        // As a wiki page reads: ids on headings, so a section
                        // can be linked to (and cited) on its own.
                        div { class: "blog-body", WikiMarkdown { source: post.body.clone(), links: Vec::new() } }
                    }
                    aside { class: "blog-cta", "aria-label": "About SandHouse",
                        p { class: "blog-cta-title", "Find the people for your project on SandHouse" }
                        p { class: "blog-cta-text",
                            "Post what you're making, find people who bring what you need, and work on it together in a board with chat, notes, wikis and todos. It's free."
                        }
                        div { class: "blog-cta-actions",
                            Link { class: "button button-primary", to: Route::discover(), "Browse Discover" }
                            Link { class: "button button-ghost", to: Route::sign_up(), "Make an account" }
                        }
                    }
                    if !post.more.is_empty() {
                        nav { class: "blog-more", "aria-label": "More from the blog",
                            h2 { "More from the blog" }
                            ul { class: "blog-list",
                                for other in post.more.iter() {
                                    li { key: "{other.slug}", PostCard { post: other.clone(), heading: false } }
                                }
                            }
                        }
                    }
                }
            }
        };
        rsx! {
            FeedLink {}
            TopBar {}
            main { class: "blog-page", {body} }
            Footer {}
        }
    }
}
