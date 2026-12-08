use dioxus::prelude::*;

use uuid::Uuid;

use super::super::{
    ctx::{Drag, DropTarget, Zone, new_page, use_board},
    dnd::{DropArea, drop_page, start_drag, takes_page},
    folders::{self, FolderMenu, FolderRename},
    page_actions::{PageActions, RenameField, menu_id},
};
use crate::{
    Route,
    components::{
        PageIcon,
        icon::{self, Icon},
        open_menu,
    },
};
use models::{board::Permission, page::PageSummary};

/// A page or folder in its space's tree, indented by `depth`; one with
/// pages under it has its icon turn into the chevron that shows them, as
/// spaces do (`SpaceItem`). A wiki's `home` page has a house for its icon.
/// Wiki pages open at the wiki's address (`wiki`), which is the editor for
/// those who can edit it and the reader for everyone else; others in the
/// editor. A folder opens and closes. Dragged, it goes before, inside or
/// after another row, of its space's tree or another's (`dnd`).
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
    let (children, holds_open, takes, takes_inside) = {
        // Looked up, not searched for: every row does this.
        let tree = ctx.page_tree.read();
        let children: Vec<PageSummary> = tree.children(page.id).cloned().collect();
        // Opened from elsewhere (a link, a new subpage): show the way down
        // to it.
        let holds_open = open_page.is_some_and(|open| open != page.id && tree.is_ancestor(page.id, open));
        // Somewhere the dragged page can go: in its space, or another that
        // takes it (`takes_page`), and not itself or a page under it;
        // inside a folder, or a page inside a page.
        let dragged = dragging.and_then(|dragged| tree.get(dragged));
        let takes = dragged.is_some_and(|dragged| {
            dragged.id != page.id && !tree.is_ancestor(dragged.id, page.id) && takes_page(ctx, dragged, page.space_id)
        });
        let inside = page.folder || dragged.is_some_and(|dragged| !dragged.folder);
        (children, holds_open, takes, inside)
    };
    // Open on the way down to the open page until toggled by hand (kept on
    // the device: `BoardCtx::set_expanded`).
    let mut renaming = use_signal(|| false);
    let editing = renaming() || (ctx.renaming)() == Some((page.id, "tree"));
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
    let is_folder = page.folder;
    // Its emoji, if it has one; otherwise a wiki's home shows as one.
    let page_icon = match (page.folder, home == Some(id)) {
        (true, _) => icon::FOLDER,
        (false, true) => icon::HOME,
        (false, false) => icon::PAGE,
    };
    let space = page.space_id;
    let add_inside = move |_| {
        if let Err(err) = new_page(ctx, space, Some(id)) {
            error.set(Some(err));
        }
    };

    rsx! {
        li {
            div {
                class,
                style: "padding-left: {indent}px;",
                draggable: if editing || !draggable { "false" } else { "true" },
                ondragstart: move |event| {
                    if draggable {
                        start_drag(ctx, &event, Drag::Page(id), &title);
                    }
                },
                ondragend: move |_| ctx.end_drag(),
                oncontextmenu: move |event| {
                    if draggable && !editing {
                        event.prevent_default();
                        open_menu(&if is_folder { folders::menu_id("tree", id) } else { menu_id("tree", id) });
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
                if editing {
                    div { class: "bw-link bw-link-renaming",
                        if page.emoji.is_some() {
                            PageIcon { emoji: page.emoji.clone() }
                        } else {
                            Icon { paths: page_icon, size: 16 }
                        }
                        if is_folder {
                            FolderRename {
                                folder: page.clone(),
                                class: "bw-rename",
                                on_done: move |_| renaming.set(false),
                                onerror: move |err| error.set(Some(err)),
                            }
                        } else {
                            RenameField {
                                page: page.clone(),
                                class: "bw-rename",
                                on_done: move |_| renaming.set(false),
                                onerror: move |err| error.set(Some(err)),
                            }
                        }
                    }
                } else if is_folder {
                    button {
                        class: "bw-link",
                        r#type: "button",
                        "aria-expanded": shown,
                        onclick: move |_| ctx.set_expanded(id, !shown),
                        Icon { paths: page_icon, size: 16 }
                        span { class: "bw-link-label", "{page.title}" }
                    }
                    if draggable {
                        span { class: "page-actions",
                            FolderMenu { folder: page.clone(), place: "tree",
                                on_rename: move |_| renaming.set(true),
                                onerror: move |err| error.set(Some(err)),
                            }
                            button {
                                class: "page-action",
                                r#type: "button",
                                title: "Add a page inside",
                                "aria-label": "Add a page inside {page.title}",
                                onclick: add_inside,
                                Icon { paths: icon::PLUS, size: 16 }
                            }
                        }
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
                    }
                    if draggable {
                        PageActions { page: page.clone(), place: "tree",
                            on_rename: move |_| renaming.set(true),
                            onerror: move |err| error.set(Some(err)),
                        }
                    }
                }
                // While another page is dragged: its top, middle and bottom,
                // laid over the row, say where it would go (a folder over a
                // page: only its top and bottom halves).
                if takes {
                    for zone in [Zone::Before, Zone::Inside, Zone::After].into_iter().filter(|zone| takes_inside || *zone != Zone::Inside) {
                        DropArea {
                            key: "{zone:?}",
                            class: match (zone, takes_inside) {
                                (Zone::Before, true) => "bw-drop bw-drop-before",
                                (Zone::Before, false) => "bw-drop bw-drop-half-top",
                                (Zone::Inside, _) => "bw-drop bw-drop-inside",
                                (Zone::After, true) => "bw-drop bw-drop-after",
                                (Zone::After, false) => "bw-drop bw-drop-half-bottom",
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
                                    drop_page(ctx, dragged, id, zone);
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
