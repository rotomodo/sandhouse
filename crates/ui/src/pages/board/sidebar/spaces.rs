use dioxus::prelude::*;

use super::{
    super::{
        ctx::{Drag, DropTarget, new_page, use_board},
        dnd::{DropArea, drop_page_in_space, drop_space, next_space, start_drag, takes_page, welcome_drop},
        space::{SpaceIcon, space_route},
        space_dialog::{SpaceActions, menu_id},
    },
    tree::PageTreeItem,
};
use crate::{
    Route,
    components::{
        ErrorLine, IconButton,
        icon::{self, Icon},
        open_menu,
    },
};
use models::{board::Permission, page::PageSummary, space::Space, wiki};

/// The board's project spaces, with a + for a new one (the space dialog).
/// Pages spaces and wikis open into their page trees.
#[component]
pub(super) fn SpacesSection() -> Element {
    let ctx = use_board();
    let spaces = ctx.nav.read().spaces.clone();
    let error = use_signal(|| None::<String>);
    let dragging_space = matches!(*ctx.drag.read(), Some(Drag::Space(_)));
    let lit_end = *ctx.target.read() == Some(DropTarget::Space { before: None });

    rsx! {
        section { class: "bw-section",
            div { class: "bw-section-head",
                h2 { "Spaces" }
                // Any member can add a private space, whatever their role.
                IconButton {
                    class: "bw-section-add",
                    label: "New project space",
                    icon: icon::PLUS,
                    size: 14,
                    onclick: move |_| ctx.dialog.open(None),
                }
            }
            ErrorLine { error: error(), class: "bw-add-error" }
            if spaces.is_empty() {
                p { class: "bw-empty",
                    "No spaces yet. Add pages, a todo board, a wiki and more with +."
                }
            }
            ul {
                class: "bw-list bw-spaces",
                // Past the last space: it goes last.
                ondragover: move |event| {
                    if dragging_space {
                        welcome_drop(ctx, &event, DropTarget::Space { before: None });
                    }
                },
                ondrop: move |event| drop_space(ctx, &event, error),
                for space in spaces {
                    SpaceItem { key: "{space.id}", space, error }
                }
                if lit_end {
                    li { class: "bw-space-end", span { class: "bw-drop-line bw-drop-line-before" } }
                }
            }
        }
    }
}

/// A space in the side panel: its icon or emoji and title, its ⋯ menu
/// (right-clicking the row opens it too), a + for a new page in spaces made
/// of them, and those pages as a tree. Its icon turns into the chevron that
/// shows and hides them on hovering the row, rather than taking a column of
/// its own. A page dropped on the row of one with a tree goes last at its
/// top (`dnd::drop_page_in_space`), from another space too.
#[component]
fn SpaceItem(space: Space, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let id = space.id;
    let open_page = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => Some(page),
        _ => None,
    };
    let (top, holds_open, home) = {
        let pages = ctx.pages.read();
        let top: Vec<PageSummary> =
            pages.iter().filter(|page| page.space_id == id && page.parent_id.is_none()).cloned().collect();
        let holds_open = open_page.is_some_and(|open| pages.iter().any(|page| page.id == open && page.space_id == id));
        // Where a wiki opens, marked with a house.
        let home = space.kind.reads_as_wiki().then(|| {
            let mine: Vec<PageSummary> =
                pages.iter().filter(|page| page.space_id == id && !page.folder).cloned().collect();
            wiki::home(&mine, space.home_page).map(|page| page.id)
        });
        (top, holds_open, home.flatten())
    };
    let on = matches!(route, Route::SpacePage { space, .. } if space == id);
    let tree = space.kind.has_page_tree();
    // Pages spaces start open, wikis closed (they have their own contents),
    // either open when one of their pages is.
    // Toggled by hand, it stays as left, on this device
    // (`BoardCtx::set_expanded`).
    let shown = tree && ctx.expanded(id).unwrap_or(space.kind.starts_expanded() || holds_open);
    let lifted = matches!(*ctx.drag.read(), Some(Drag::Space(dragged)) if dragged == id);
    let other_space = matches!(*ctx.drag.read(), Some(Drag::Space(dragged)) if dragged != id);
    let lit = *ctx.target.read() == Some(DropTarget::Space { before: Some(id) });
    // A page dragged here from its tree, or another space's.
    let page_lands = tree
        && match *ctx.drag.read() {
            Some(Drag::Page(dragged)) => {
                ctx.page_tree.read().get(dragged).is_some_and(|page| takes_page(ctx, page, id))
            }
            _ => false,
        };
    let page_over = *ctx.target.read() == Some(DropTarget::Pages { space: id });
    let draggable = ctx.can_in(id, Permission::Spaces);
    let title = space.title.clone();

    let add = move |_| {
        if let Err(err) = new_page(ctx, id, None) {
            error.set(Some(err));
        }
    };

    rsx! {
        li { class: "bw-space",
            div {
                class: match (lifted, page_over) {
                    (true, _) => "bw-tree-row bw-space-row bw-tree-row-lifted",
                    (false, true) => "bw-tree-row bw-space-row bw-tree-row-drop-inside",
                    (false, false) => "bw-tree-row bw-space-row",
                },
                draggable: if draggable { "true" } else { "false" },
                ondragstart: move |event| {
                    if draggable {
                        start_drag(ctx, &event, Drag::Space(id), &title);
                    }
                },
                ondragend: move |_| ctx.end_drag(),
                oncontextmenu: move |event| {
                    event.prevent_default();
                    open_menu(&menu_id("side", id));
                },
                if lit {
                    span { class: "bw-drop-line bw-drop-line-before", style: "left: 8px;" }
                }
                if tree && !top.is_empty() {
                    button {
                        class: if shown { "bw-tree-toggle bw-tree-toggle-open" } else { "bw-tree-toggle" },
                        style: "left: 6px;",
                        r#type: "button",
                        "aria-label": if shown { "Hide its pages" } else { "Show its pages" },
                        "aria-expanded": shown,
                        onclick: move |_| ctx.set_expanded(id, !shown),
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                }
                Link {
                    class: if on { "bw-link bw-link-on" } else { "bw-link" },
                    to: space_route(&space),
                    "aria-current": if on { "page" },
                    draggable: "false",
                    SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
                    span { class: "bw-link-label", "{space.title}" }
                    if space.is_public {
                        span { class: "bw-public", title: "Anyone with the link can read it", "Public" }
                    }
                    if space.private {
                        span { class: "bw-public bw-private", title: "Private: only you can see it",
                            Icon { paths: icon::LOCK, size: 12 }
                        }
                    }
                    if let Some(members) = &space.members {
                        span { class: "bw-public bw-private", title: "Only {members.len()} chosen members can see it",
                            Icon { paths: icon::PEOPLE, size: 12 }
                        }
                    }
                }
                span { class: "page-actions",
                    SpaceActions { space: space.clone(), place: "side", onerror: move |err| error.set(Some(err)) }
                    if tree && ctx.can_in(id, Permission::Edit) {
                        button {
                            class: "page-action",
                            r#type: "button",
                            title: "New page",
                            "aria-label": "New page in {space.title}",
                            onclick: add,
                            Icon { paths: icon::PLUS, size: 16 }
                        }
                    }
                }
                // While another space is dragged: its top half puts that one
                // before this, its bottom half after.
                if other_space {
                    DropArea {
                        class: "bw-drop bw-drop-half-top",
                        target: DropTarget::Space { before: Some(id) },
                        ondrop: move |event: DragEvent| drop_space(ctx, &event, error),
                    }
                    DropArea {
                        class: "bw-drop bw-drop-half-bottom",
                        target: DropTarget::Space { before: next_space(ctx, id) },
                        ondrop: move |event: DragEvent| drop_space(ctx, &event, error),
                    }
                }
                if page_lands {
                    DropArea {
                        class: "bw-drop bw-drop-whole",
                        target: DropTarget::Pages { space: id },
                        ondrop: move |event: DragEvent| {
                            event.prevent_default();
                            event.stop_propagation();
                            let dragged = *ctx.drag.peek();
                            ctx.end_drag();
                            if let Some(Drag::Page(dragged)) = dragged {
                                drop_page_in_space(ctx, dragged, id);
                            }
                        },
                    }
                }
            }
            if shown {
                ul { class: "bw-list bw-tree",
                    for page in top {
                        PageTreeItem { key: "{page.id}", page, depth: 1, wiki: space.kind.reads_as_wiki(), home, error }
                    }
                }
            }
        }
    }
}
