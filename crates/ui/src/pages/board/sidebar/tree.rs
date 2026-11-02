use dioxus::prelude::*;

use uuid::Uuid;

use super::super::{
    ctx::{Drag, DropTarget, Zone, use_board},
    dnd::{DropArea, drop_page, is_ancestor, start_drag},
    page_actions::{PageActions, RenameField, menu_id},
};
use models::{board::Permission, page::PageSummary};
use crate::{
    Route,
    components::{
        icon::{self, Icon},
        PageIcon, open_menu,
    },
};

/// A page in its space's tree, indented by `depth`; one with pages under it
/// has its icon turn into the chevron that shows them, as spaces do
/// (`SpaceItem`). A wiki's `home` page has a house for its icon. Wiki
/// pages open at the
/// wiki's address (`wiki`), which is the editor for those who can edit it
/// and the reader for everyone else; others in the editor.
#[component]
pub(super) fn PageTreeItem(
    page: PageSummary,
    depth: u32,
    wiki: bool,
    home: Option<Uuid>,
    error: Signal<Option<String>>,
) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let open_page = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } | Route::History { page, .. } => Some(page),
        _ => None,
    };
    // The page being dragged, if one is.
    let dragging = match *ctx.drag.read() {
        Some(Drag::Page(dragged)) => Some(dragged),
        _ => None,
    };
    let draggable = ctx.can_in(page.space_id, Permission::Edit);
    let (children, holds_open, takes) = {
        let nav = ctx.nav.read();
        let children: Vec<PageSummary> = nav.pages.iter().filter(|child| child.parent_id == Some(page.id)).cloned().collect();
        // Opened from elsewhere (a link, a new subpage): show the way down
        // to it.
        let holds_open = open_page.is_some_and(|open| open != page.id && is_ancestor(&nav.pages, page.id, open));
        // Somewhere the dragged page can go: in the same space, and not
        // itself or a page under it.
        let takes = dragging.is_some_and(|dragged| {
            dragged != page.id
                && nav.pages.iter().any(|p| p.id == dragged && p.space_id == page.space_id)
                && !is_ancestor(&nav.pages, dragged, page.id)
        });
        (children, holds_open, takes)
    };
    // Open on the way down to the open page until toggled by hand (kept on
    // the device: `BoardCtx::set_expanded`).
    let mut renaming = use_signal(|| false);
    let shown = ctx.expanded(page.id).unwrap_or(holds_open);
    let indent = depth * 16;
    let on = open_page == Some(page.id);
    let id = page.id;
    let hint = match *ctx.target.read() {
        Some(DropTarget::Page { row, zone }) if row == id => Some(zone),
        _ => None,
    };
    let mut class = String::from("bw-tree-row");
    if on {
        class.push_str(" bw-tree-row-on");
    }
    if dragging == Some(id) {
        class.push_str(" bw-tree-row-lifted");
    }
    if hint == Some(Zone::Inside) {
        class.push_str(" bw-tree-row-drop-inside");
    }
    let title = page.display_title().to_owned();
    // Its emoji, if it has one; otherwise a wiki's home shows as one.
    let page_icon = if home == Some(id) { icon::HOME } else { icon::PAGE };

    rsx! {
        li {
            div {
                class,
                style: "padding-left: {indent}px;",
                draggable: if renaming() || !draggable { "false" } else { "true" },
                ondragstart: move |event| {
                    if draggable {
                        start_drag(ctx, &event, Drag::Page(id), &title);
                    }
                },
                ondragend: move |_| ctx.end_drag(),
                oncontextmenu: move |event| {
                    if draggable && !renaming() {
                        event.prevent_default();
                        open_menu(&menu_id("tree", id));
                    }
                },
                if let Some(zone @ (Zone::Before | Zone::After)) = hint {
                    span {
                        class: if zone == Zone::Before { "bw-drop-line bw-drop-line-before" } else { "bw-drop-line bw-drop-line-after" },
                        style: "left: {indent + 8}px;",
                    }
                }
                if !children.is_empty() {
                    button {
                        class: if shown { "bw-tree-toggle bw-tree-toggle-open" } else { "bw-tree-toggle" },
                        style: "left: {indent + 6}px;",
                        r#type: "button",
                        "aria-label": if shown { "Hide pages under this one" } else { "Show pages under this one" },
                        "aria-expanded": shown,
                        onclick: move |_| ctx.set_expanded(id, !shown),
                        Icon { paths: icon::CHEVRON_RIGHT, size: 14 }
                    }
                }
                if renaming() {
                    div { class: "bw-link bw-link-renaming",
                        if page.emoji.is_some() {
                            PageIcon { emoji: page.emoji.clone() }
                        } else {
                            Icon { paths: page_icon, size: 16 }
                        }
                        RenameField { page: page.clone(), class: "bw-rename", on_done: move |_| renaming.set(false) }
                    }
                } else {
                    Link {
                        class: if on { "bw-link bw-link-on" } else { "bw-link" },
                        to: if wiki { Route::WikiReader { id: ctx.id(), page: page.id } } else { Route::PageView { id: ctx.id(), page: page.id } },
                        "aria-current": if on { "page" },
                        // Not draggable itself, so dragging it drags the row.
                        draggable: "false",
                        if page.emoji.is_some() {
                            PageIcon { emoji: page.emoji.clone() }
                        } else {
                            Icon { paths: page_icon, size: 16 }
                        }
                        span { class: "bw-link-label", "{page.display_title()}" }
                        if page.is_template {
                            span { class: "bw-template-mark", title: "Template", "aria-label": "(template)",
                                Icon { paths: icon::TEMPLATE, size: 12 }
                            }
                        }
                        // Seen by fewer than its space (`PageLimit`).
                        if let Some(limit) = page.limit {
                            span { class: "bw-template-mark", title: "{limit.label()}", "aria-label": "({limit.label()})",
                                Icon { paths: icon::LOCK, size: 12 }
                            }
                        }
                    }
                    if draggable {
                        PageActions { page: page.clone(), place: "tree",
                            on_rename: move |_| renaming.set(true),
                            onerror: move |err| error.set(Some(err)),
                        }
                    }
                }
                // While another page is dragged: its top, middle and bottom,
                // laid over the row, say where it would go.
                if takes {
                    for zone in [Zone::Before, Zone::Inside, Zone::After] {
                        DropArea {
                            key: "{zone:?}",
                            class: match zone {
                                Zone::Before => "bw-drop bw-drop-before",
                                Zone::Inside => "bw-drop bw-drop-inside",
                                Zone::After => "bw-drop bw-drop-after",
                            },
                            target: DropTarget::Page { row: id, zone },
                            ondrop: move |event: DragEvent| {
                                event.prevent_default();
                                event.stop_propagation();
                                let dragged = *ctx.drag.peek();
                                ctx.end_drag();
                                if let Some(Drag::Page(dragged)) = dragged {
                                    if zone == Zone::Inside {
                                        ctx.set_expanded(id, true);
                                    }
                                    drop_page(ctx, dragged, id, zone, error);
                                }
                            },
                        }
                    }
                }
            }
            if shown {
                ul { class: "bw-list",
                    for child in children {
                        PageTreeItem { key: "{child.id}", page: child, depth: depth + 1, wiki, home, error }
                    }
                }
            }
        }
    }
}
