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
        DESCRIPTION_CHARS, EmptyState, ErrorLine, Footer, LoadError, Loading, LoadingBoundary, LoadingInline, PageIcon,
        PageMeta, PagerLink, PdfButton, PreloadEditor, ReaderFrame, TopBar,
        editor::LiveEditor,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        not_found, public_wiki_page_pdf, toc_headings,
    },
    pages::public_items::{Gone, Head, PublicSpaceIndex, place_of, updated},
};
use models::{
    item::{ItemKind, ItemRef},
    page::PageSummary,
    space::{PublicWiki as Wiki, SpaceKind},
    wiki::{self, WikiPageView},
};

/// Both public wiki addresses, as one layout: the reader, for the space
/// and page in the address. The reader stays as you go from page to page
/// (or from the wiki's own address to a page), and only the page's text
/// changes; the routes themselves show nothing more.
#[component]
pub fn PublicWikiFrame() -> Element {
    let (space, page) = match use_route::<Route>() {
        Route::PublicWiki { space } => (space, None),
        Route::PublicWikiPage { space, page } => (space, Some(page)),
        _ => return rsx! {},
    };
    rsx! {
        PreloadEditor {}
        TopBar {}
        main { class: "wr-public", LoadingBoundary { ReaderLoader { space, page } } }
        Footer {}
    }
}

/// `/w/<space>`: the wiki's home page (`PublicWikiFrame` shows it).
#[component]
pub fn PublicWiki(space: Uuid) -> Element {
    let _ = space;
    rsx! {}
}

/// `/w/<space>/<page>` (`PublicWikiFrame` shows it).
#[component]
pub fn PublicWikiPage(space: Uuid, page: Uuid) -> Element {
    let _ = (space, page);
    rsx! {}
}

/// What `ReaderLoader` loads: the space, and its open page (none for a
/// wiki with no pages, or another kind of space's own page). `true` with
/// the error: it isn't there.
type Loaded = Result<(Wiki, Option<WikiPageView>), (bool, String)>;

/// The wiki, and the page (`None` for its home, if it has any), rendered
/// on the server so the page arrives filled in for readers and search
/// engines alike. While another page loads, the last one stays up (with
/// the one asked for marked in the list), so nothing but the text
/// changes once it's in.
#[component]
fn ReaderLoader(space: Uuid, page: Option<Uuid>) -> Element {
    // One request: the space and its open page (a wiki's home page when
    // the address names none).
    let loaded = use_reloaded(use_reactive!(|(space, page)| async move {
        let found = api::pages::public_wiki_view(space, page).await.map_err(not_found)?;
        let view = found.view();
        Ok::<_, (bool, String)>((found.wiki, view))
    }))?;
    // Written during render, read only here: nothing listens to it.
    let mut last = use_hook(|| CopyValue::new(None::<Loaded>));
    if let Some(fresh) = loaded.and_then(|loaded| loaded.read().clone()) {
        last.set(Some(fresh));
    }
    let shown = last.read().clone();

    match shown {
        None => rsx! { Loading {} },
        // A diagram, slides or study space's own page: what's in it.
        Some(Ok((wiki, None))) if wiki.space.kind != SpaceKind::Wiki => {
            rsx! { PublicSpaceIndex { space: wiki } }
        }
        Some(Ok((wiki, view))) => rsx! { PublicView { wiki, view, selected: page } },
        Some(Err((true, _))) => rsx! { Gone { what: "wiki", icon: icon::WIKI } },
        Some(Err((false, err))) => rsx! { LoadError { what: "open this wiki", err } },
    }
}

/// `selected`: the page the address names, marked in the list at once,
/// before it's loaded.
#[component]
fn PublicView(wiki: Wiki, view: Option<WikiPageView>, selected: Option<Uuid>) -> Element {
    let space = wiki.space.id;
    let title = wiki.space.title.clone();
    let mut error = use_signal(|| None::<String>);
    rsx! {
        Head { place: place_of(&wiki), title: None::<String>, kind: None::<ItemKind>, linked: true,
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
                // A date, not "3h ago": it's what readers outside the board
                // want.
                let byline = updated(view.page.updated_at);
                let home = wiki.space.kind == SpaceKind::Wiki
                    && wiki::home(&wiki.pages, wiki.space.home_page).is_some_and(|home| home.id == view.page.id);
                rsx! {
                    PageMeta { title: "{page_title} · {title}", description, path, kind: "article" }
                    WikiReading { view, at: ReadAt::Public(space), byline, home, selected }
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
/// `selected` marks another page in the list than the one shown (one on
/// its way). Given another page, the frame and the list stay, and only
/// the page's text starts over (`PageText`).
#[component]
pub(crate) fn WikiReading(
    view: WikiPageView,
    at: ReadAt,
    #[props(default)] byline: Option<String>,
    #[props(default)] home: bool,
    #[props(default)] selected: Option<Uuid>,
) -> Element {
    let page = &view.page;
    let id = page.id;
    let current = selected.unwrap_or(id);
    let (prev, next) = wiki::neighbors(&view.pages, id);
    let pager = |page: &PageSummary| PagerLink { to: at.route(page.id), title: page.display_title().to_owned() };
    let (prev, next) = (prev.map(pager), next.map(pager));
    // Chapters opened or folded by hand, for both copies of the contents.
    // Going to a page opens the way to it again.
    let mut opened = use_signal(HashMap::<Uuid, bool>::new);
    let path = wiki::path_to(&view.pages, current);
    use_effect(use_reactive!(|path| {
        opened.write().retain(|page, _| !path.contains(page));
    }));

    rsx! {
        ReaderFrame {
            // The same for every page of the wiki, as the frame stays.
            root_id: "wr-{page.space_id}",
            nav_label: "Pages in this wiki",
            nav_name: "Pages",
            nav: rsx! {
                if home {
                    WikiSearch { space: page.space_id, at, place: SearchPlace::Side }
                }
                p { class: "wr-side-head", "Pages" }
                Contents { pages: view.pages.clone(), current, at, opened }
            },
            headings: toc_headings(&page.body),
            pager_label: "Previous and next pages",
            prev,
            next,
            {crate::keyed(rsx! { PageText { key: "{id}", view: view.clone(), at, byline, home } })}
        }
    }
}

/// The page itself, in the reader: its title, text and what links to it.
/// Keyed by the page, so its links (and what they listen for) start over
/// on each one.
#[component]
fn PageText(view: WikiPageView, at: ReadAt, byline: Option<String>, home: bool) -> Element {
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

    rsx! {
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
