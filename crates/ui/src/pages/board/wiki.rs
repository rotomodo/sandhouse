//! Wikis: a space's pages read like a docs site, with `[[Page title]]`
//! links between them. Its pages are ordinary pages (edited in `page.rs`,
//! with their history in `history.rs`). Those who can edit the wiki get
//! that editor straight away, as in a pages space, typing wherever they
//! click; a public wiki's editor links to its public copy. Everyone else
//! reads it here: the space opens on its home page (`wiki::home`: the one
//! set from a page's ⋯ menu, or else its first), and each page has the
//! wiki's contents down the side, its headings, what links to it, and the
//! pages before and after.
//! The reader itself is shared with the public copy of a wiki
//! (`pages::public_wiki`), which anyone with the link can read once it's
//! published from the space's settings.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PageView, PaneHeader, new_page, page::SpaceCrumb, pages_space::when_edited, refresh::use_refreshed,
    space::SpaceIcon, space_dialog::SpaceActions, use_board,
};
use crate::{
    Route,
    cache::{Key, use_cached},
    components::{
        ErrorLine, LoadError, Loading, NotHere, PdfButton, PublicButton, Redirect, ago, board_page_pdf,
        icon::{self, Icon},
        not_found,
    },
    keyed,
    pages::public_wiki::{ReadAt, WikiReading},
};
use models::{
    board::Permission,
    page::PageSummary,
    space::{Space, SpaceKind},
    wiki,
};

/// `/boards/<id>/s/<space>` for a wiki: on to its home page's own address
/// (showing it meanwhile), or a way to start one.
#[component]
pub fn WikiHome(space: Space) -> Element {
    let ctx = use_board();
    let listed = ctx.docs.listed(space.board_id);
    let first = if listed {
        let mine: Vec<PageSummary> =
            ctx.pages.read().iter().filter(|page| page.space_id == space.id && !page.folder).cloned().collect();
        wiki::home(&mine, space.home_page).map(|page| page.id)
    } else {
        // The one set, before the board's documents are listed here (and
        // in the server's render).
        space.home_page
    };
    match first {
        None if !listed => rsx! { Loading {} },
        Some(page) => keyed(rsx! {
            Redirect { key: "{page}", to: Route::WikiReader { id: space.board_id, page },
                WikiReader { id: space.board_id, page }
            }
        }),
        None => rsx! { EmptyWiki { space } },
    }
}

/// A wiki with no pages yet: what a wiki's for, and the first page.
#[component]
fn EmptyWiki(space: Space) -> Element {
    let ctx = use_board();
    let mut error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();
    let can_edit = ctx.can_in(space.id, Permission::Edit);
    let space_id = space.id;
    let start = move |_| {
        error.set(None);
        if let Err(err) = new_page(ctx, space_id, None) {
            error.set(Some(format!("Couldn't add a page: {err}")));
        }
    };
    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| error.set(Some(err)) }
            },
            SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
            span { "{space.title}" }
        }
        div { class: "bw-scroll",
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::WIKI, size: 24 } }
                h2 { "No pages yet" }
                p {
                    "Wikis support large groups of pages that nest and link to each other by title: write [[Page title]], or [[Page title|other words]]. "
                    "Wikis can be made public."
                }
                p {
                    if space.is_public {
                        "This wiki is public: anyone with its link can read it."
                    } else {
                        "Only the board can read it, unless it's made public from the wiki's settings (⋯)."
                    }
                }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", onclick: start,
                        Icon { paths: icon::PLUS, size: 14 }
                        "Write the home page"
                    }
                }
            }
        }
    }
}

/// `/boards/<id>/wiki/<page>`: one wiki page, in the editor for those who
/// can edit the wiki, read for everyone else.
#[component]
pub fn WikiReader(id: Uuid, page: Uuid) -> Element {
    let ctx = use_board();
    // From the board's documents on this device, which have its pages
    // that aren't in the trash: a trashed one falls through to the
    // reader's notice. Until they're listed (and in the server's render)
    // the reader decides, from the page it loads.
    let space = ctx.pages.read().iter().find(|found| found.id == page).map(|found| found.space_id);
    if space.is_some_and(|space| ctx.can_in(space, Permission::Edit)) {
        return rsx! { PageView { id, page } };
    }
    rsx! { WikiPageReader { id, page } }
}

/// One wiki page, read.
#[component]
fn WikiPageReader(id: Uuid, page: Uuid) -> Element {
    let ctx = use_board();
    // A page read before shows at once, from the cache, and is fetched
    // again in the background (`use_refreshed`).
    let loaded = use_cached((id, page), |(_, page)| Key::WikiPage(*page), |_| true, load_wiki_page)?;
    let shown = use_refreshed(&loaded, (id, page), |(gone, _)| *gone, load_wiki_page);

    match &shown.result {
        Some(Ok(view)) if view.page.id == page && view.page.trashed_at.is_some() => rsx! {
            TrashedNotice { key: "{page}-trashed", view: view.clone() }
        },
        // Theirs to edit, as the board's documents weren't listed yet.
        Some(Ok(view)) if view.page.id == page && ctx.can_in(view.page.space_id, Permission::Edit) => rsx! {
            PageView { id, page }
        },
        // Keyed, so the reader (and what it listens for) starts fresh on
        // each page.
        Some(Ok(view)) if view.page.id == page => rsx! { BoardReader { key: "{page}", view: view.clone() } },
        None | Some(Ok(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            Loading {}
        },
        Some(Err((true, _))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            div { class: "bw-scroll",
                NotHere { icon: icon::WIKI, noun: "page", back: Route::BoardPage { id },
                    hint: "It may have been deleted for good, along with the page or space it was in.",
                }
            }
        },
        Some(Err((false, err))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            LoadError { what: "open this page", err }
        },
    }
}

async fn load_wiki_page((id, page): (Uuid, Uuid)) -> Result<wiki::WikiPageView, (bool, String)> {
    api::pages::wiki_page(id, page).await.map_err(not_found)
}

/// The reader inside the board, for those who can't edit the wiki: the
/// page, with where it sits in the header.
#[component]
fn BoardReader(view: wiki::WikiPageView) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut error = use_signal(|| None::<String>);
    let page = view.page.clone();
    let page_id = page.id;
    let space_id = page.space_id;
    let space = ctx.space(space_id);
    let title = page.display_title().to_owned();
    let board_name = ctx.board.read().name.clone();
    let trail = ancestors(&view.pages, page.parent_id);
    let mid = trail.len().saturating_sub(1);
    let byline = match &page.updated_by {
        Some(user) => format!("Edited {} by {}", when_edited(&ago(page.updated_at)), user.display_name()),
        None => format!("Edited {}", when_edited(&ago(page.updated_at))),
    };
    let home = is_home(space.as_ref(), &view.pages, page_id);

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if let Some(space) = space.clone() {
                    if space.is_public {
                        PublicButton { route: Route::PublicWikiPage { space: space.id, page: page_id } }
                    }
                    SpaceActions { space, place: "head", onerror: move |err| error.set(Some(err)) }
                }
                PdfButton {
                    class: "wk-icon-button",
                    href: board_page_pdf(board, page_id),
                    title: title.clone(),
                    onerror: move |err| error.set(Some(err)),
                }
                Link { class: "wk-icon-button", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
            },
            // On phones only the way back, as in the editor (wiki.css).
            span { class: "wk-path",
                SpaceCrumb { space: space_id }
                for (i, ancestor) in trail.iter().enumerate() {
                    span { key: "{ancestor.id}", class: if i < mid { "wk-crumb-step wk-crumb-mid" } else { "wk-crumb-step" },
                        if i == mid && mid > 0 {
                            span { class: "wk-crumb-more", "aria-hidden": "true",
                                span { class: "wk-sep", "›" }
                                "…"
                            }
                        }
                        span { class: "wk-sep", "aria-hidden": "true", "›" }
                        Link { class: "wk-crumb", to: Route::WikiReader { id: board, page: ancestor.id },
                            if let Some(emoji) = &ancestor.emoji {
                                span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                            }
                            span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                        }
                    }
                }
                span { class: "wk-sep", "aria-hidden": "true", "›" }
                span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                    if let Some(emoji) = &page.emoji {
                        span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                    }
                    span { class: "wk-crumb-label", "{title}" }
                }
            }
        }
        div { class: "bw-scroll",
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            WikiReading { view, at: ReadAt::Board(board), byline, home }
        }
    }
}

/// A wiki page in the trash: a pointer to it there, rather than the page.
/// Opening it (`PageView`) offers to put it back.
#[component]
fn TrashedNotice(view: wiki::WikiPageView) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let page = view.page;
    rsx! {
        PaneHeader {
            SpaceCrumb { space: page.space_id }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{page.display_title()}" }
            }
        }
        div { class: "bw-scroll",
            div { class: "wk-trashed-banner", role: "status",
                Icon { paths: icon::TRASH, size: 16 }
                span { class: "wk-trashed-text", "This page is in the trash, so the wiki doesn't show it." }
                Link { class: "button button-ghost button-small", to: Route::PageView { id: board, page: page.id }, "Open it" }
                Link { class: "button button-ghost button-small", to: Route::Trash { id: board }, "Go to the trash" }
            }
        }
    }
}

/// Whether `page` is the wiki's home page (`wiki::home`), which has a
/// search box atop it. `pages` are the space's.
pub(super) fn is_home(space: Option<&Space>, pages: &[PageSummary], page: Uuid) -> bool {
    space.is_some_and(|space| {
        space.kind == SpaceKind::Wiki && wiki::home(pages, space.home_page).is_some_and(|home| home.id == page)
    })
}

/// The pages `parent` is in, top level first, ending with `parent`.
fn ancestors(pages: &[PageSummary], parent: Option<Uuid>) -> Vec<PageSummary> {
    let mut chain: Vec<PageSummary> = Vec::new();
    let mut at = parent;
    while let Some(id) = at {
        let Some(page) = pages.iter().find(|p| p.id == id) else {
            break;
        };
        if chain.len() == pages.len() {
            break;
        }
        chain.push(page.clone());
        at = page.parent_id;
    }
    chain.reverse();
    chain
}
