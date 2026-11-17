//! `/boards/<id>/s/<space>` for a pages space: its pages, Plane style. The
//! whole tree in one list, each page indented under the one it sits in,
//! with a + and ⋯ on each row (`page_actions.rs`). Drawn from the side
//! panel's copy of the tree (`BoardCtx::pages`, the documents on this
//! device), so there's nothing to fetch.
//! One page opens in `page.rs`.

use dioxus::prelude::*;

use super::{
    PaneHeader,
    folders::{self, FolderMenu, FolderRename},
    new_page,
    page_actions::{PageActions, RenameField, menu_id},
    space::SpaceIcon,
    space_dialog::SpaceActions,
    use_board,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, Loading, PageIcon, ago,
        icon::{self, Icon},
        open_menu,
    },
};
use models::{board::Permission, page::PageSummary, space::Space};

/// How far each level of the tree is indented, in pixels.
const INDENT_PX: usize = 24;

#[component]
pub(super) fn PagesSpace(space: Space) -> Element {
    let ctx = use_board();
    let mut error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();
    let space_id = space.id;
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let listed = ctx.docs.listed(space.board_id);
    let rows: Vec<(PageSummary, usize)> = {
        let pages = ctx.pages.read();
        let mine: Vec<PageSummary> = pages.iter().filter(|page| page.space_id == space_id).cloned().collect();
        tree_rows(&mine).into_iter().map(|(page, depth)| (page.clone(), depth)).collect()
    };
    let mut add = move || {
        error.set(new_page(ctx, space_id, None).err());
    };
    let count = rows.iter().filter(|(page, _)| !page.folder).count();

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| error.set(Some(err)) }
                if can_edit {
                    button {
                        class: "button button-primary button-small",
                        r#type: "button",
                        onclick: move |_| add(),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New page"
                    }
                }
            },
            SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
            span { "{space.title}" }
            if count > 0 {
                span { class: "wk-count", "aria-label": "{count} pages", "{count}" }
            }
        }
        div { class: "bw-scroll",
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            if !listed {
                Loading {}
            } else if rows.is_empty() {
                EmptyState { icon: icon::PAGE, title: "No pages yet",
                    action: rsx! {
                        if can_edit {
                            button {
                                class: "button button-primary button-small",
                                r#type: "button",
                                onclick: move |_| add(),
                                Icon { paths: icon::PLUS, size: 14 }
                                "New page"
                            }
                        }
                    },
                    "Pages are for what should outlast the chat: plans, specs, how-tos and meeting notes. "
                    "They're written in Markdown, everyone on the board can read them, and they nest, so a "
                    "page can hold pages of its own."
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

/// One page (or folder) in the list, indented by `depth`, with its + and ⋯
/// on hover, the ⋯ on right-clicking it too.
#[component]
fn WikiRow(page: PageSummary, depth: usize, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let id = ctx.id();
    let mut renaming = use_signal(|| false);
    let indent = 20 + depth * INDENT_PX;
    let has_menu = ctx.can_in(page.space_id, Permission::Edit);
    let page_id = page.id;
    let editing = renaming() || (ctx.renaming)() == Some((page_id, "list"));
    let menu = if page.folder { folders::menu_id("list", page_id) } else { menu_id("list", page_id) };

    rsx! {
        li { class: "wk-row",
            oncontextmenu: move |event| {
                if has_menu && !editing {
                    event.prevent_default();
                    open_menu(&menu);
                }
            },
            if page.folder {
                div { class: "wk-row-link", style: "padding-left: {indent}px;",
                    Icon { paths: icon::FOLDER, size: 16 }
                    if editing {
                        FolderRename {
                            folder: page.clone(),
                            class: "wk-rename",
                            on_done: move |_| renaming.set(false),
                            onerror: move |err| error.set(Some(err)),
                        }
                    } else {
                        span { class: "wk-row-title", "{page.title}" }
                    }
                }
                if has_menu && !editing {
                    span { class: "page-actions",
                        FolderMenu { folder: page.clone(), place: "list",
                            on_rename: move |_| renaming.set(true),
                            onerror: move |err| error.set(Some(err)),
                        }
                    }
                }
            } else if editing {
                div { class: "wk-row-link", style: "padding-left: {indent}px;",
                    PageIcon { emoji: page.emoji.clone() }
                    RenameField {
                        page: page.clone(),
                        class: "wk-rename",
                        on_done: move |_| renaming.set(false),
                        onerror: move |err| error.set(Some(err)),
                    }
                }
            } else {
                Link {
                    class: "wk-row-link",
                    to: Route::PageView { id, page: page.id },
                    style: "padding-left: {indent}px;",
                    PageIcon { emoji: page.emoji.clone() }
                    span { class: if page.title.is_empty() { "wk-row-title wk-untitled" } else { "wk-row-title" },
                        "{page.display_title()}"
                    }
                    span { class: "wk-row-when", "edited {when_edited(&ago(page.updated_at))}" }
                }
                if has_menu {
                    PageActions { page: page.clone(), place: "list",
                        on_rename: move |_| renaming.set(true),
                        onerror: move |err| error.set(Some(err)),
                    }
                }
            }
        }
    }
}

/// The tree as rows, depth first, each with how deep it is; siblings stay
/// in the order given (oldest first). A page whose parent isn't in the list
/// counts as a top-level one; pages caught in a cycle aren't reachable from
/// the top and are left out.
pub(super) fn tree_rows(pages: &[PageSummary]) -> Vec<(&PageSummary, usize)> {
    let is_top = |page: &PageSummary| page.parent_id.is_none_or(|parent| !pages.iter().any(|p| p.id == parent));
    let mut rows = Vec::with_capacity(pages.len());
    // Reversed onto a stack, so the first sibling comes out first.
    let mut stack: Vec<(&PageSummary, usize)> =
        pages.iter().filter(|page| is_top(page)).rev().map(|page| (page, 0)).collect();
    while let Some((page, depth)) = stack.pop() {
        // Bounded, in case of duplicate ids.
        if rows.len() == pages.len() {
            break;
        }
        rows.push((page, depth));
        stack.extend(
            pages.iter().filter(|child| child.parent_id == Some(page.id)).rev().map(|child| (child, depth + 1)),
        );
    }
    rows
}

/// `ago`'s "just now", "5m" or "Oct 3", to follow "edited": "just now",
/// "5m ago", "on Oct 3".
pub(super) fn when_edited(ago: &str) -> String {
    let relative =
        ago.len() > 1 && ago.ends_with(['m', 'h', 'd']) && ago[..ago.len() - 1].chars().all(|c| c.is_ascii_digit());
    match ago {
        "just now" => ago.to_owned(),
        _ if relative => format!("{ago} ago"),
        _ => format!("on {ago}"),
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: String::new(),
            emoji: None,
            is_template: false,
            updated_at: Utc::now(),
            folder: false,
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
