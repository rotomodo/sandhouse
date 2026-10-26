//! Wikis: a space's pages read like a docs site, with `[[Page title]]`
//! links between them. Its pages are ordinary pages (edited in `page.rs`,
//! with their history in `history.rs`); this is how they read: the space
//! opens on its first page, and each page has the wiki's contents down the
//! side, its headings, what links to it, and the pages before and after.
//! The reader itself is shared with the public copy of a wiki
//! (`pages::public_wiki`), which anyone with the link can read once it's
//! published from the space's settings.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader, new_page, page::SpaceCrumb, pages_space::when_edited, space::SpaceIcon, space_dialog::SpaceActions,
    use_board,
};
use crate::{
    api,
    models::{board::Permission, page::PageSummary, space::Space, wiki},
    ui::{
        Route,
        components::{
            PrintButton, ago,
            icon::{self, Icon},
        },
        error_text, keyed,
        pages::public_wiki::{ReadAt, WikiReading},
    },
};

/// `/boards/<id>/s/<space>` for a wiki: its first page, read, or a way to
/// start one.
#[component]
pub fn WikiHome(space: Space) -> Element {
    let ctx = use_board();
    let first = {
        let nav = ctx.nav.read();
        let mine: Vec<PageSummary> = nav.pages.iter().filter(|page| page.space_id == space.id).cloned().collect();
        wiki::reading_order(&mine).first().map(|page| page.id)
    };
    match first {
        Some(page) => keyed(rsx! { WikiReader { key: "{page}", id: space.board_id, page } }),
        None => rsx! { EmptyWiki { space } },
    }
}

/// A wiki with no pages yet: what a wiki's for, and the first page.
#[component]
fn EmptyWiki(space: Space) -> Element {
    let ctx = use_board();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();
    let can_edit = ctx.can_in(space.id, Permission::Edit);
    let space_id = space.id;
    let start = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = new_page(ctx, space_id, None).await {
                error.set(Some(format!("Couldn't add a page: {err}")));
            }
            busy.set(false);
        });
    };
    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| error.set(Some(err)) }
            },
            SpaceIcon { space: space.clone(), size: 16 }
            span { "{space.title}" }
        }
        div { class: "bw-scroll",
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::WIKI, size: 24 } }
                h2 { "No pages yet" }
                p {
                    "A wiki is pages meant to be read: guides, references, the rules of the game. They nest, "
                    "and link to each other by title: write [[Page title]], or [[Page title|other words]]. "
                    "Readers get the pages down the side and each page's headings to jump to."
                }
                p {
                    if space.is_public {
                        "This wiki is public: anyone with its link can read it."
                    } else {
                        "Only the board can read it, unless it's made public from the wiki's settings (⋯)."
                    }
                }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(), onclick: start,
                        Icon { paths: icon::PLUS, size: 14 }
                        "Write the first page"
                    }
                }
            }
        }
    }
}

/// `/boards/<id>/wiki/<page>`: one wiki page, read.
#[component]
pub fn WikiReader(id: Uuid, page: Uuid) -> Element {
    let loaded = use_server_future(use_reactive!(|(id, page)| async move {
        api::pages::wiki_page(id, page)
            .await
            .map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))
    }))?;

    match &*loaded.read() {
        Some(Ok(view)) if view.page.id == page && view.page.trashed_at.is_some() => rsx! {
            TrashedNotice { key: "{page}-trashed", view: view.clone() }
        },
        // Keyed, so the reader (and what it listens for) starts fresh on
        // each page.
        Some(Ok(view)) if view.page.id == page => rsx! { BoardReader { key: "{page}", view: view.clone() } },
        None | Some(Ok(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            p { class: "feed-note", "Loading…" }
        },
        Some(Err((true, _))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            div { class: "bw-scroll",
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::WIKI, size: 24 } }
                    h2 { "This page isn't here" }
                    p { "It may have been deleted for good, along with the page or space it was in." }
                    Link { class: "button button-ghost button-small", to: Route::BoardPage { id }, "Back to the board" }
                }
            }
        },
        Some(Err((false, err))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Wiki" } }
            p { class: "feed-note feed-error", "Couldn't open this page: {err}" }
        },
    }
}

/// The reader inside the board: the page, with where it sits in the
/// header, and for those who can, ways to edit it and add to the wiki.
#[component]
fn BoardReader(view: wiki::WikiPageView) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let page = view.page.clone();
    let page_id = page.id;
    let space_id = page.space_id;
    let space = ctx.space(space_id);
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let title = page.display_title().to_owned();
    let board_name = ctx.board.read().name.clone();
    let trail = ancestors(&view.pages, page.parent_id);
    let mid = trail.len().saturating_sub(1);
    let byline = match &page.updated_by {
        Some(user) => format!("Edited {} by {}", when_edited(&ago(page.updated_at)), user.display_name()),
        None => format!("Edited {}", when_edited(&ago(page.updated_at))),
    };

    let add_page = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = new_page(ctx, space_id, None).await {
                error.set(Some(format!("Couldn't add a page: {err}")));
            }
            busy.set(false);
        });
    };

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if let Some(space) = space.clone() {
                    if space.is_public {
                        Link {
                            class: "button button-ghost button-small wk-head-button wr-public-badge",
                            to: Route::PublicWikiPage { space: space.id, page: page_id },
                            title: "This wiki is public: see this page as anyone with the link does",
                            Icon { paths: icon::LINK_OUT, size: 14 }
                            span { class: "wk-head-label", "Public" }
                        }
                    }
                    SpaceActions { space, place: "head", onerror: move |err| error.set(Some(err)) }
                }
                PrintButton { class: "wk-icon-button" }
                Link { class: "wk-icon-button", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
                if can_edit {
                    button {
                        class: "button button-ghost button-small wk-head-button",
                        r#type: "button",
                        title: "Add a page to this wiki",
                        "aria-label": "New page",
                        disabled: busy(),
                        onclick: add_page,
                        Icon { paths: icon::PLUS, size: 14 }
                        span { class: "wk-head-label", "New page" }
                    }
                    Link { class: "button button-primary button-small", to: Route::PageView { id: board, page: page_id },
                        Icon { paths: icon::PENCIL, size: 14 }
                        "Edit"
                    }
                }
            },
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
                        span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                    }
                }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{title}" }
            }
        }
        div { class: "bw-scroll",
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            WikiReading { view, at: ReadAt::Board(board), byline }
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
