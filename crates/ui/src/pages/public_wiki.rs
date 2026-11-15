//! `/w/<space>` and `/w/<space>/<page>`: a public wiki, for anyone with
//! the link, signed in or not; and a public study space's notes (its own
//! page, `/w/<space>`, is `public_items::PublicSpaceIndex`, as for diagram
//! and slides spaces). Read only, and without who wrote what; the
//! wiki's board publishes it from the space's settings (`board/space_dialog.rs`).
//!
//! Also the reader itself (`WikiReading`), which the board's own wiki pages
//! use too (`board/wiki.rs`): the wiki's pages down the side, the page,
//! "On this page" from its headings, what links to it, and the pages before
//! and after it, in the reader layout the help centre shares
//! (`components::ReaderFrame`).

use std::collections::HashMap;

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route, address,
    cache::use_reloaded,
    components::{
        DESCRIPTION_CHARS, EmptyState, ErrorLine, Footer, LoadError, Loading, LoadingBoundary, LoadingInline, Missing,
        PageIcon, PageMeta, PagerLink, PdfButton, ReaderFrame, TopBar,
        editor::LiveEditor,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        not_found, public_wiki_page_pdf, toc_headings,
    },
    pages::public_items::{PublicSpaceIndex, space_phrase},
};
use models::{
    item::{ItemKind, ItemRef},
    page::PageSummary,
    space::{PublicWiki as Wiki, SpaceKind},
    wiki::{self, WikiPageView},
};

/// `/w/<space>`: the wiki's home page.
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

/// The wiki, and the page (`None` for its home, if it has any), rendered
/// on the server so the page arrives filled in for readers and search
/// engines alike.
#[component]
fn PublicReader(space: Uuid, page: Option<Uuid>) -> Element {
    rsx! {
        TopBar {}
        main { class: "wr-public", LoadingBoundary { ReaderLoader { space, page } } }
        Footer {}
    }
}

#[component]
fn ReaderLoader(space: Uuid, page: Option<Uuid>) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|(space, page)| async move {
        let wiki = api::spaces::public_wiki(space).await.map_err(not_found)?;
        // A wiki opens at its home page; other spaces at their own.
        let first = (wiki.space.kind == SpaceKind::Wiki)
            .then(|| wiki::home(&wiki.pages, wiki.space.home_page).map(|home| home.id))
            .flatten();
        let page = page.or(first);
        let view = match page {
            Some(page) => Some(api::pages::public_wiki_page(space, page).await.map_err(not_found)?),
            None => None,
        };
        Ok::<_, (bool, String)>((wiki, view))
    }))?
    else {
        return rsx! { Loading {} };
    };

    match &*loaded.read() {
        None => rsx! { Loading {} },
        // A diagram, slides or study space's own page: what's in it.
        Some(Ok((wiki, None))) if wiki.space.kind != SpaceKind::Wiki => {
            rsx! { PublicSpaceIndex { space: wiki.clone() } }
        }
        Some(Ok((wiki, view))) => {
            rsx! { PublicView { key: "{space}-{page:?}", wiki: wiki.clone(), view: view.clone() } }
        }
        Some(Err((true, _))) => rsx! {
            Missing { title: "Not found · SandHouse" }
            EmptyState { icon: icon::WIKI, title: "This wiki isn't here",
                action: rsx! { Link { class: "button button-ghost button-small", to: Route::Home {}, "Go to SandHouse" } },
                "It may not be public any more, or the page may have been moved or deleted."
            }
        },
        Some(Err((false, err))) => rsx! { LoadError { what: "open this wiki", err } },
    }
}

#[component]
fn PublicView(wiki: Wiki, view: Option<WikiPageView>) -> Element {
    let space = wiki.space.id;
    let title = wiki.space.title.clone();
    let mut error = use_signal(|| None::<String>);
    rsx! {
        header { class: "wr-public-head",
            span { class: "wr-public-icon",
                match wiki.space.emoji.clone() {
                    Some(emoji) => rsx! { span { class: "space-emoji", "aria-hidden": "true", "{emoji}" } },
                    None => rsx! { Icon { paths: icon::space_kind(wiki.space.kind), size: 20 } },
                }
            }
            div { class: "wr-public-name",
                Link { class: "wr-public-title", to: Route::PublicWiki { space }, "{title}" }
                span { class: "wr-public-board",
                    "{space_phrase(wiki.space.kind)} on "
                    Link { to: Route::BoardPage { id: wiki.space.board_id }, "{wiki.board_name}" }
                }
            }
            if let Some(view) = &view {
                PdfButton {
                    class: "wk-icon-button wr-public-pdf",
                    href: public_wiki_page_pdf(space, view.page.id),
                    title: view.page.display_title().to_owned(),
                    onerror: move |err| error.set(Some(err)),
                }
            }
        }
        ErrorLine { error: error(), class: "form-error wr-public-error" }
        match view {
            Some(view) => {
                let page_title = view.page.display_title().to_owned();
                let description = wiki::excerpt(&view.page.body, DESCRIPTION_CHARS);
                // The page's own address, also when it's open at the wiki's
                // (its home page).
                let path = address(&Route::PublicWikiPage { space, page: view.page.id });
                // A date, not "3h ago": the same on the server as in the
                // browser, and it's what readers outside the board want.
                let updated = format!("Last updated {}", view.page.updated_at.format("%B %-d, %Y"));
                let home = wiki.space.kind == SpaceKind::Wiki
                    && wiki::home(&wiki.pages, wiki.space.home_page).is_some_and(|home| home.id == view.page.id);
                rsx! {
                    PageMeta { title: "{page_title} · {title}", description, path, kind: "article" }
                    WikiReading { view, at: ReadAt::Public(space), byline: updated, home }
                }
            }
            None => rsx! {
                PageMeta { title: "{title}", path: address(&Route::PublicWiki { space }), noindex: true }
                EmptyState { icon: icon::WIKI, title: "Nothing here yet", "This wiki doesn't have any pages yet. Come back later." }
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

/// A wiki page, read (see `components::ReaderFrame`): the wiki's pages down
/// the left, the page in the middle, "On this page" on the right; where the
/// pane is too narrow for those, they fold up above the page. `byline` goes
/// under the title. The wiki's `home` page has a search box atop it.
#[component]
pub(crate) fn WikiReading(
    view: WikiPageView,
    at: ReadAt,
    #[props(default)] byline: Option<String>,
    #[props(default)] home: bool,
) -> Element {
    let page = &view.page;
    let id = page.id;
    let title = page.display_title().to_owned();
    let links = wiki::link_table(&view.pages, |p| at.route(p.id).to_string());
    // Every heading's anchor, for "On this page" to go to in the text.
    let anchors: Vec<String> = wiki::headings(&page.body).into_iter().map(|h| h.anchor).collect();
    // Its links to other things, as its readers here may see them: on a
    // public wiki, only what's public.
    let public = matches!(at, ReadAt::Public(_));
    let item_links = use_link_source(page.board_id, ItemRef::new(ItemKind::Page, id), public);
    use_links_in(item_links, page.body.clone());
    let (prev, next) = wiki::neighbors(&view.pages, id);
    let pager = |page: &PageSummary| PagerLink { to: at.route(page.id), title: page.display_title().to_owned() };
    let (prev, next) = (prev.map(pager), next.map(pager));
    // Chapters opened or folded by hand, for both copies of the contents.
    // Going to a page opens the way to it again.
    let mut opened = use_signal(HashMap::<Uuid, bool>::new);
    let path = wiki::path_to(&view.pages, id);
    use_effect(use_reactive!(|path| {
        opened.write().retain(|page, _| !path.contains(page));
    }));

    rsx! {
        ReaderFrame {
            root_id: "wr-{id}",
            nav_label: "Pages in this wiki",
            nav_name: "Pages",
            nav: rsx! {
                if home {
                    WikiSearch { space: page.space_id, at, place: SearchPlace::Side }
                }
                p { class: "wr-side-head", "Pages" }
                Contents { pages: view.pages.clone(), current: id, at, opened }
            },
            headings: toc_headings(&page.body),
            pager_label: "Previous and next pages",
            prev,
            next,
            if home {
                WikiSearch { space: page.space_id, at, place: SearchPlace::Top }
            }
            if let Some(emoji) = &page.emoji {
                div { class: "wk-emoji wk-emoji-static", "aria-hidden": "true", "{emoji}" }
            }
            h1 { class: "wr-title", "{title}" }
            if let Some(byline) = byline {
                p { class: "wr-byline", "{byline}" }
            }
            div { class: "wr-body",
                LiveEditor {
                    id: "wr-body-{id}",
                    source: page.body.clone(),
                    editable: false,
                    wiki_links: Some(links),
                    anchors: Some(anchors.clone()),
                    empty: "This page is empty.",
                }
            }
            if !view.linked_from.is_empty() {
                section { class: "wr-backlinks",
                    h2 { "Linked from" }
                    ul {
                        for from in view.linked_from.iter() {
                            li { key: "{from.id}",
                                Link { to: at.route(from.id),
                                    PageIcon { emoji: from.emoji.clone(), size: 14 }
                                    span { "{from.display_title()}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Where a `WikiSearch` sits. Each page that has one renders it twice,
/// once where wide panes show it and once where narrow ones do, and the
/// styles show one: it takes no room above the page where there's room
/// beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SearchPlace {
    /// Above the title, where the pane is narrow.
    Top,
    /// Atop the reader's list of pages, where that's down the side.
    Side,
    /// In the editor's header bar, where the pane is wide.
    Head,
}

impl SearchPlace {
    fn class(self) -> &'static str {
        match self {
            SearchPlace::Top => "wiki-search wiki-search-top",
            SearchPlace::Side => "wiki-search wiki-search-side",
            SearchPlace::Head => "wiki-search wiki-search-head",
        }
    }
}

/// A search box for one wiki (`space`): the pages saying what's typed,
/// titles first, each with a bit of what it says, in a list under the box.
/// Enter opens the first. On the wiki's home page, in the reader and in
/// the board's editor (`place`).
#[component]
pub(crate) fn WikiSearch(space: Uuid, at: ReadAt, place: SearchPlace) -> Element {
    let mut text = use_signal(String::new);
    let mut open = use_signal(|| false);
    // Asked again as the typing pauses; a new letter drops the last ask.
    let hits = use_resource(move || async move {
        let typed = text();
        wiki::search_text(&typed)?;
        crate::sleep(200).await;
        let found = match at {
            ReadAt::Board(board) => api::pages::search_wiki(board, space, typed).await,
            ReadAt::Public(_) => api::pages::search_public_wiki(space, typed).await,
        };
        Some(found.map_err(|err| crate::error_text(&err)))
    });
    let mut done = move || {
        text.set(String::new());
        open.set(false);
    };
    let first = match &*hits.read() {
        Some(Some(Ok(found))) => found.first().map(|hit| hit.id),
        _ => None,
    };
    let showing = open() && wiki::search_text(&text.read()).is_some();

    rsx! {
        div { class: place.class(),
            form {
                class: "search",
                role: "search",
                onsubmit: move |evt| {
                    evt.prevent_default();
                    if let Some(page) = first {
                        done();
                        navigator().push(at.route(page));
                    }
                },
                Icon { paths: icon::SEARCH, size: 16 }
                input {
                    r#type: "search",
                    placeholder: "Search this wiki",
                    "aria-label": "Search this wiki",
                    autocomplete: "off",
                    value: "{text}",
                    oninput: move |evt| {
                        text.set(evt.value());
                        open.set(true);
                    },
                    onfocus: move |_| open.set(true),
                    onblur: move |_| open.set(false),
                    onkeydown: move |evt| {
                        if evt.key() == Key::Named(NamedKey::Escape) {
                            done();
                        }
                    },
                }
            }
            if showing {
                // Pressing in the list keeps the box focused, so the list
                // stays until the link's click goes through.
                div { class: "wiki-search-results", onmousedown: move |evt| evt.prevent_default(),
                    match &*hits.read() {
                        Some(Some(Ok(found))) if found.is_empty() => rsx! { p { class: "wiki-search-note", "No pages match." } },
                        Some(Some(Ok(found))) => rsx! {
                            ul {
                                for hit in found.iter().cloned() {
                                    li { key: "{hit.id}",
                                        Link { to: at.route(hit.id), onclick: move |_| done(),
                                            span { class: "wiki-search-title",
                                                PageIcon { emoji: hit.emoji.clone(), size: 14 }
                                                span { "{hit.display_title()}" }
                                            }
                                            if !hit.snippet.is_empty() {
                                                span { class: "wiki-search-snippet", "{hit.snippet}" }
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        Some(Some(Err(err))) => rsx! { ErrorLine { error: Some(format!("Couldn't search: {err}")), class: "form-error wiki-search-note" } },
                        _ => rsx! { p { class: "wiki-search-note", LoadingInline {} } },
                    }
                }
            }
        }
    }
}

/// The wiki's pages as a tree, in reading order, with the one open marked
/// and the chapters away from it folded (`wiki::contents`).
#[component]
fn Contents(pages: Vec<PageSummary>, current: Uuid, at: ReadAt, opened: Signal<HashMap<Uuid, bool>>) -> Element {
    let rows: Vec<(PageSummary, usize, bool, bool)> = wiki::contents(&pages, current, &opened.read())
        .into_iter()
        .map(|row| (row.page.clone(), row.depth, row.parent, row.open))
        .collect();
    rsx! {
        ul { class: "wr-tree",
            for (page, depth, parent, open) in rows {
                li { key: "{page.id}", class: if parent { "wr-tree-item wr-tree-parent" } else { "wr-tree-item" },
                    Link {
                        class: if page.id == current { "wr-tree-link wr-here" } else { "wr-tree-link" },
                        to: at.route(page.id),
                        style: "padding-left: {8 + depth.min(6) * 14}px;",
                        "aria-current": if page.id == current { "page" },
                        if let Some(emoji) = &page.emoji {
                            span { class: "space-emoji wr-tree-emoji", "aria-hidden": "true", "{emoji}" }
                        }
                        span { class: if page.title.trim().is_empty() { "wr-tree-title wk-untitled" } else { "wr-tree-title" },
                            "{page.display_title()}"
                        }
                    }
                    if parent {
                        button {
                            class: if open { "wr-tree-toggle wr-tree-toggle-open" } else { "wr-tree-toggle" },
                            r#type: "button",
                            "aria-label": if open { "Hide pages under this one" } else { "Show pages under this one" },
                            "aria-expanded": open,
                            onclick: move |_| {
                                opened.write().insert(page.id, !open);
                            },
                            Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                        }
                    }
                }
            }
        }
    }
}
