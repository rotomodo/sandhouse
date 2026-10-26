//! `/w/<space>` and `/w/<space>/<page>`: a public wiki, for anyone with
//! the link, signed in or not. Read only, and without who wrote what; the
//! wiki's board publishes it from the space's settings (`board/space_dialog.rs`).
//!
//! Also the reader itself (`WikiReading`), which the board's own wiki pages
//! use too (`board/wiki.rs`): the wiki's pages down the side, the page,
//! "On this page" from its headings, what links to it, and the pages before
//! and after it.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::{
        page::PageSummary,
        space::{PublicWiki as Wiki, SpaceKind},
        wiki::{self, Heading, WikiPageView},
    },
    ui::{
        Route,
        components::{
            Footer, PrintButton, TopBar,
            icon::{self, Icon},
            markdown::WikiMarkdown,
        },
        error_text,
    },
};

/// How long a page's description (for search results and link previews)
/// can be.
const DESCRIPTION_CHARS: usize = 150;

/// `/w/<space>`: the wiki's first page.
#[component]
pub fn PublicWiki(space: Uuid) -> Element {
    rsx! {
        PublicReader { space, page: None }
    }
}

/// `/w/<space>/<page>`.
#[component]
pub fn PublicWikiPage(space: Uuid, page: Uuid) -> Element {
    rsx! {
        PublicReader { space, page: Some(page) }
    }
}

/// The wiki, and the page (`None` for its first, if it has any), rendered
/// on the server so the page arrives filled in for readers and search
/// engines alike.
#[component]
fn PublicReader(space: Uuid, page: Option<Uuid>) -> Element {
    let loaded = use_server_future(use_reactive!(|(space, page)| async move {
        let not_found = |err: HttpError| (err.status == StatusCode::NOT_FOUND, error_text(&err));
        let wiki = api::spaces::public_wiki(space).await.map_err(not_found)?;
        let page = page.or_else(|| wiki::reading_order(&wiki.pages).first().map(|first| first.id));
        let view = match page {
            Some(page) => Some(api::pages::public_wiki_page(space, page).await.map_err(not_found)?),
            None => None,
        };
        Ok::<_, (bool, String)>((wiki, view))
    }))?;

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Ok((wiki, view))) => rsx! { PublicView { key: "{space}-{page:?}", wiki: wiki.clone(), view: view.clone() } },
        Some(Err((true, _))) => rsx! {
            document::Title { "Not found · SandHouse" }
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::WIKI, size: 24 } }
                h2 { "This wiki isn't here" }
                p { "It may not be public any more, or the page may have been moved or deleted." }
                Link { class: "button button-ghost button-small", to: Route::Home {}, "Go to SandHouse" }
            }
        },
        Some(Err((false, err))) => rsx! { p { class: "feed-note feed-error", "Couldn't open this wiki: {err}" } },
    };
    rsx! {
        TopBar {}
        main { class: "wr-public", {body} }
        Footer {}
    }
}

#[component]
fn PublicView(wiki: Wiki, view: Option<WikiPageView>) -> Element {
    let space = wiki.space.id;
    let title = wiki.space.title.clone();
    rsx! {
        header { class: "wr-public-head",
            span { class: "wr-public-icon",
                match wiki.space.emoji.clone() {
                    Some(emoji) => rsx! { span { class: "space-emoji", "aria-hidden": "true", "{emoji}" } },
                    None => rsx! { Icon { paths: icon::space_kind(SpaceKind::Wiki), size: 20 } },
                }
            }
            div { class: "wr-public-name",
                Link { class: "wr-public-title", to: Route::PublicWiki { space }, "{title}" }
                span { class: "wr-public-board",
                    "A wiki on "
                    Link { to: Route::BoardPage { id: wiki.space.board_id }, "{wiki.board_name}" }
                }
            }
            if view.is_some() {
                PrintButton { class: "wk-icon-button wr-public-print" }
            }
        }
        match view {
            Some(view) => {
                let page_title = view.page.display_title().to_owned();
                let description = wiki::excerpt(&view.page.body, DESCRIPTION_CHARS);
                // A date, not "3h ago": the same on the server as in the
                // browser, and it's what readers outside the board want.
                let updated = format!("Last updated {}", view.page.updated_at.format("%B %-d, %Y"));
                rsx! {
                    document::Title { "{page_title} · {title}" }
                    if !description.is_empty() {
                        document::Meta { name: "description", content: "{description}" }
                    }
                    document::Meta { property: "og:title", content: "{page_title} · {title}" }
                    WikiReading { view, at: ReadAt::Public(space), byline: updated }
                }
            }
            None => rsx! {
                document::Title { "{title}" }
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::WIKI, size: 24 } }
                    h2 { "Nothing here yet" }
                    p { "This wiki doesn't have any pages yet. Come back later." }
                }
            },
        }
    }
}

/// Where the reader's links go: the board's own wiki pages (`board`'s id),
/// or the public copy (the wiki's id).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ReadAt {
    Board(Uuid),
    Public(Uuid),
}

impl ReadAt {
    pub(crate) fn route(self, page: Uuid) -> Route {
        match self {
            ReadAt::Board(id) => Route::WikiReader { id, page },
            ReadAt::Public(space) => Route::PublicWikiPage { space, page },
        }
    }
}

/// Follows links in the page itself without reloading the app, the way
/// `Link` does: those to this site go through the router (sent back over
/// the channel), and those to a heading just scroll there. Others, and
/// clicks meant for a new tab, are left to the browser. Listens on the
/// reader's own element, so it goes when the reader does.
pub(crate) const FOLLOW_JS: &str = r#"
const [id] = await dioxus.recv();
const root = document.getElementById(id);
if (root) {
    root.addEventListener('click', (event) => {
        if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        const link = event.target.closest && event.target.closest('a[href]');
        if (!link || !root.contains(link) || !(link.closest('.markdown') || link.hasAttribute('data-jump'))) return;
        const href = link.getAttribute('href');
        if (href.startsWith('#')) {
            const to = document.getElementById(decodeURIComponent(href.slice(1)));
            if (to) {
                event.preventDefault();
                to.scrollIntoView({ behavior: 'smooth', block: 'start' });
            }
            return;
        }
        if (link.target || link.origin !== location.origin) return;
        event.preventDefault();
        dioxus.send(link.pathname + link.search + link.hash);
    });
}
// Kept open, so the channel stays up while the reader's there.
await new Promise(() => {});
"#;

/// A wiki page, read: the wiki's pages down the left, the page in the
/// middle, "On this page" on the right; where the pane is too narrow for
/// those, they fold up above the page. `byline` goes under the title.
#[component]
pub(crate) fn WikiReading(view: WikiPageView, at: ReadAt, #[props(default)] byline: Option<String>) -> Element {
    let page = &view.page;
    let id = page.id;
    let root_id = format!("wr-{id}");
    let title = page.display_title().to_owned();
    let links = wiki::link_table(&view.pages, |p| at.route(p.id).to_string());
    let headings: Vec<Heading> = wiki::headings(&page.body).into_iter().filter(|h| h.level <= 3).collect();
    let (prev, next) = wiki::neighbors(&view.pages, id);
    let (prev, next) = (prev.cloned(), next.cloned());
    let has_toc = headings.len() > 1;

    {
        let root_id = root_id.clone();
        use_effect(move || {
            let root_id = root_id.clone();
            spawn(async move {
                let mut follow = document::eval(FOLLOW_JS);
                if follow.send((root_id,)).is_err() {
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
    }

    rsx! {
        div { class: "wr", id: "{root_id}",
            div { class: if has_toc { "wr-grid wr-has-toc" } else { "wr-grid" },
                nav { class: "wr-side wr-side-nav", "aria-label": "Pages in this wiki",
                    p { class: "wr-side-head", "Pages" }
                    Contents { pages: view.pages.clone(), current: id, at }
                }
                article { class: "wr-article",
                    details { class: if has_toc { "wr-fold" } else { "wr-fold wr-fold-nav-only" },
                        summary { class: "wr-fold-summary",
                            Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                            if has_toc { "Pages and contents" } else { "Pages" }
                        }
                        div { class: "wr-fold-body",
                            div { class: "wr-fold-nav",
                                p { class: "wr-side-head", "Pages" }
                                Contents { pages: view.pages.clone(), current: id, at }
                            }
                            if has_toc {
                                div { class: "wr-fold-toc",
                                    p { class: "wr-side-head", "On this page" }
                                    Toc { headings: headings.clone() }
                                }
                            }
                        }
                    }
                    h1 { class: "wr-title", "{title}" }
                    if let Some(byline) = byline {
                        p { class: "wr-byline", "{byline}" }
                    }
                    div { class: "wr-body",
                        WikiMarkdown { source: page.body.clone(), links, empty: "This page is empty." }
                    }
                    if !view.linked_from.is_empty() {
                        section { class: "wr-backlinks",
                            h2 { "Linked from" }
                            ul {
                                for from in view.linked_from.iter() {
                                    li { key: "{from.id}",
                                        Link { to: at.route(from.id),
                                            Icon { paths: icon::PAGE, size: 14 }
                                            span { "{from.display_title()}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if prev.is_some() || next.is_some() {
                        nav { class: "wr-pager", "aria-label": "Previous and next pages",
                            if let Some(prev) = prev {
                                Link { class: "wr-pager-link wr-pager-prev", to: at.route(prev.id), rel: "prev",
                                    span { class: "wr-pager-dir", "Previous" }
                                    span { class: "wr-pager-title", "{prev.display_title()}" }
                                }
                            }
                            if let Some(next) = next {
                                Link { class: "wr-pager-link wr-pager-next", to: at.route(next.id), rel: "next",
                                    span { class: "wr-pager-dir", "Next" }
                                    span { class: "wr-pager-title", "{next.display_title()}" }
                                }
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
}

/// The wiki's pages as a tree, in reading order, with the one open marked.
#[component]
fn Contents(pages: Vec<PageSummary>, current: Uuid, at: ReadAt) -> Element {
    let rows: Vec<(PageSummary, usize)> = wiki::outline(&pages).into_iter().map(|(page, depth)| (page.clone(), depth)).collect();
    rsx! {
        ul { class: "wr-tree",
            for (page, depth) in rows {
                li { key: "{page.id}",
                    Link {
                        class: if page.id == current { "wr-tree-link wr-here" } else { "wr-tree-link" },
                        to: at.route(page.id),
                        style: "padding-left: {8 + depth.min(6) * 14}px;",
                        "aria-current": if page.id == current { "page" },
                        span { class: if page.title.trim().is_empty() { "wr-tree-title wk-untitled" } else { "wr-tree-title" },
                            "{page.display_title()}"
                        }
                    }
                }
            }
        }
    }
}

/// "On this page": the page's headings, as links that scroll to them (see
/// `FOLLOW_JS`), indented by level.
#[component]
pub(crate) fn Toc(headings: Vec<Heading>) -> Element {
    let top = headings.iter().map(|heading| heading.level).min().unwrap_or(1);
    rsx! {
        ul { class: "wr-toc",
            for heading in headings {
                li { key: "{heading.anchor}", class: "wr-toc-level-{heading.level - top}",
                    a { href: "#{heading.anchor}", "data-jump": "true", "{heading.text}" }
                }
            }
        }
    }
}
