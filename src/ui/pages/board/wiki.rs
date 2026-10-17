//! `/boards/<id>/pages`: the board's pages, Plane style. The whole tree in
//! one list, each page indented under the one it sits in, with a + and ⋯
//! on each row (`page_actions.rs`). Drawn from the side panel's copy of the tree
//! (`BoardCtx::nav`), so there's nothing to fetch. One page opens in
//! `wiki_page.rs`.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader, new_page,
    page_actions::{PageActions, RenameField},
    use_board,
};
use crate::{
    models::page::PageSummary,
    ui::{
        Route,
        components::{
            ago,
            icon::{self, Icon},
        },
    },
};

/// How far each level of the tree is indented, in pixels.
const INDENT_PX: usize = 24;

#[component]
pub fn Wiki(id: Uuid) -> Element {
    let ctx = use_board();
    let error = use_signal(|| None::<String>);
    let busy = use_signal(|| false);
    let board_name = ctx.board.read().name.clone();
    let rows: Vec<(PageSummary, usize)> =
        tree_rows(&ctx.nav.read().pages).into_iter().map(|(page, depth)| (page.clone(), depth)).collect();
    let count = rows.len();

    rsx! {
        document::Title { "Pages · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                button {
                    class: "button button-primary button-small",
                    r#type: "button",
                    disabled: busy(),
                    onclick: move |_| add_page(ctx, None, busy, error),
                    Icon { paths: icon::PLUS, size: 14 }
                    "New page"
                }
            },
            Icon { paths: icon::PAGE, size: 16 }
            span { "Pages" }
            if count > 0 {
                span { class: "wk-count", "aria-label": "{count} pages", "{count}" }
            }
        }
        div { class: "bw-scroll",
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            if rows.is_empty() {
                div { class: "wk-empty",
                    span { class: "wk-empty-icon", Icon { paths: icon::PAGE, size: 24 } }
                    h2 { "No pages yet" }
                    p {
                        "Pages are for what should outlast the chat: plans, specs, how-tos and meeting notes. "
                        "They're written in Markdown, anyone on the board can edit them, and they nest, so a "
                        "page can hold pages of its own."
                    }
                    button {
                        class: "button button-primary button-small",
                        r#type: "button",
                        disabled: busy(),
                        onclick: move |_| add_page(ctx, None, busy, error),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New page"
                    }
                }
            } else {
                ul { class: "wk-list", "aria-label": "Pages",
                    for (page, depth) in rows {
                        WikiRow { key: "{page.id}", page, depth, error }
                    }
                }
            }
        }
    }
}

/// One page in the list, indented by `depth`, with its + and ⋯ on hover.
#[component]
fn WikiRow(page: PageSummary, depth: usize, error: Signal<Option<String>>) -> Element {
    let id = use_board().id();
    let mut renaming = use_signal(|| false);
    let indent = 20 + depth * INDENT_PX;

    rsx! {
        li { class: "wk-row",
            if renaming() {
                div { class: "wk-row-link", style: "padding-left: {indent}px;",
                    Icon { paths: icon::PAGE, size: 16 }
                    RenameField { page: page.clone(), class: "wk-rename", on_done: move |_| renaming.set(false) }
                }
            } else {
                Link {
                    class: "wk-row-link",
                    to: Route::WikiPage { id, page: page.id },
                    style: "padding-left: {indent}px;",
                    Icon { paths: icon::PAGE, size: 16 }
                    span { class: if page.title.is_empty() { "wk-row-title wk-untitled" } else { "wk-row-title" },
                        "{page.display_title()}"
                    }
                    span { class: "wk-row-when", "edited {when_edited(&ago(page.updated_at))}" }
                }
                PageActions { page: page.clone(), place: "list",
                    on_rename: move |_| renaming.set(true),
                    onerror: move |err| error.set(Some(err)),
                }
            }
        }
    }
}

/// `new_page`, one at a time, with any error shown above the list.
fn add_page(ctx: BoardCtx, parent: Option<Uuid>, mut busy: Signal<bool>, mut error: Signal<Option<String>>) {
    if busy() {
        return;
    }
    busy.set(true);
    error.set(None);
    spawn(async move {
        if let Err(err) = new_page(ctx, parent).await {
            error.set(Some(format!("Couldn't add a page: {err}")));
        }
        busy.set(false);
    });
}

/// The tree as rows, depth first, each with how deep it is; siblings stay
/// in the order given (oldest first). A page whose parent isn't in the list
/// counts as a top-level one; pages caught in a cycle aren't reachable from
/// the top and are left out.
pub(super) fn tree_rows(pages: &[PageSummary]) -> Vec<(&PageSummary, usize)> {
    let is_top = |page: &PageSummary| page.parent_id.is_none_or(|parent| !pages.iter().any(|p| p.id == parent));
    let mut rows = Vec::with_capacity(pages.len());
    // Reversed onto a stack, so the first sibling comes out first.
    let mut stack: Vec<(&PageSummary, usize)> = pages.iter().filter(|page| is_top(page)).rev().map(|page| (page, 0)).collect();
    while let Some((page, depth)) = stack.pop() {
        // Bounded, in case of duplicate ids.
        if rows.len() == pages.len() {
            break;
        }
        rows.push((page, depth));
        stack.extend(pages.iter().filter(|child| child.parent_id == Some(page.id)).rev().map(|child| (child, depth + 1)));
    }
    rows
}

/// `ago`'s "just now", "5m" or "Oct 3", to follow "edited": "just now",
/// "5m ago", "on Oct 3".
pub(super) fn when_edited(ago: &str) -> String {
    let relative = ago.len() > 1
        && ago.ends_with(['m', 'h', 'd'])
        && ago[..ago.len() - 1].chars().all(|c| c.is_ascii_digit());
    match ago {
        "just now" => ago.to_owned(),
        _ if relative => format!("{ago} ago"),
        _ => format!("on {ago}"),
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            parent_id: parent.map(Uuid::from_u128),
            title: String::new(),
            updated_at: Utc::now(),
        }
    }

    fn ids(rows: &[(&PageSummary, usize)]) -> Vec<(u128, usize)> {
        rows.iter().map(|(page, depth)| (page.id.as_u128(), *depth)).collect()
    }

    #[test]
    fn the_tree_is_depth_first_in_order() {
        let pages = [page(1, None), page(2, Some(1)), page(3, None), page(4, Some(2)), page(5, Some(1))];
        assert_eq!(ids(&tree_rows(&pages)), [(1, 0), (2, 1), (4, 2), (5, 1), (3, 0)]);
    }

    #[test]
    fn orphans_go_at_the_top_and_cycles_are_left_out() {
        let pages = [page(1, Some(99)), page(2, Some(3)), page(3, Some(2))];
        assert_eq!(ids(&tree_rows(&pages)), [(1, 0)]);
        assert!(tree_rows(&[]).is_empty());
    }

    #[test]
    fn edited_times_read_as_a_phrase() {
        assert_eq!(when_edited("just now"), "just now");
        assert_eq!(when_edited("5m"), "5m ago");
        assert_eq!(when_edited("12h"), "12h ago");
        assert_eq!(when_edited("3d"), "3d ago");
        assert_eq!(when_edited("Oct 3"), "on Oct 3");
        assert_eq!(when_edited("Mar 12"), "on Mar 12");
    }
}
