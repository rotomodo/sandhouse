//! Folders (`models::folder`) in a space: where you are among them and
//! the folders there (`FolderBar`, atop a space's cards), a folder's ⋯
//! (`FolderMenu`, there and in the side panel's tree), and moving a
//! document into one from its own ⋯ (`MoveTo`). Folders are documents
//! (`FOLDER`) on this device: listed with the board's pages
//! (`BoardCtx::pages`, marked `folder`), made and renamed here, offline
//! too; moves are the server's. The one open is in the address
//! (`?folder=`).

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{BoardCtx, dnd::is_ancestor, pages_space::tree_rows, use_board};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownLabel, DropdownSeparator, TitleField,
        icon::{self, Icon},
        open_menu,
    },
    error_text,
};
use models::{
    board::Permission,
    folder::{FOLDER, FolderFile, MAX_TITLE, NEW_TITLE},
    page::PageSummary,
    space::Space,
};

/// The folders in `space`, in their order.
pub(super) fn folders_in(ctx: BoardCtx, space: Uuid) -> Vec<PageSummary> {
    ctx.pages.read().iter().filter(|page| page.folder && page.space_id == space).cloned().collect()
}

/// The folder something under `parent` is in: `parent`, or for a page
/// under pages, the folder the top one is in.
pub(super) fn folder_of(pages: &[PageSummary], parent: Option<Uuid>) -> Option<Uuid> {
    let mut at = parent;
    for _ in 0..=pages.len() {
        let page = pages.iter().find(|page| Some(page.id) == at)?;
        if page.folder {
            return Some(page.id);
        }
        at = page.parent_id;
    }
    None
}

/// The space's list, open in `folder`.
pub(super) fn folder_route(ctx: BoardCtx, space: Uuid, folder: Option<Uuid>) -> Route {
    Route::SpacePage { id: ctx.id(), space, folder, layout: String::new() }
}

/// Makes a folder in `space` (in `parent`, if given), which then shows its
/// name ready to type over in `place`, the side panel's tree (`"tree"`) or
/// the space's list (`"list"`; `BoardCtx::renaming`).
pub(super) fn new_folder(
    ctx: BoardCtx,
    space: Uuid,
    parent: Option<Uuid>,
    place: &'static str,
    onerror: EventHandler<String>,
) {
    let made = serde_json::to_value(FolderFile { title: NEW_TITLE.to_owned() })
        .map_err(|err| err.to_string())
        .and_then(|value| ctx.docs.create(ctx.id(), space, parent, &FOLDER, &value));
    match made {
        Ok(id) => {
            ctx.set_expanded(parent.unwrap_or(space), true);
            let mut renaming = ctx.renaming;
            renaming.set(Some((id, place)));
        }
        Err(err) => onerror.call(format!("Couldn't add a folder: {err}")),
    }
}

/// Moves document `doc` into folder `to` (`None`: the top of its space),
/// last there, then `on_moved`. Shown there at once; the server's copy
/// follows either way, which puts it back if the move failed.
fn move_doc(ctx: BoardCtx, doc: Uuid, to: Option<Uuid>, onerror: EventHandler<String>, on_moved: EventHandler<()>) {
    let board = ctx.id();
    ctx.docs.moved(board, doc, to, None);
    spawn(async move {
        if let Err(err) = api::space_docs::move_space_doc(board, doc, to, None).await {
            onerror.call(format!("Couldn't move it: {}", error_text(&err)));
        }
        ctx.docs.refresh(board);
        on_moved.call(());
    });
}

/// A folder's name as a box to type a new one in: Enter or clicking away
/// saves, Esc doesn't. Shown at once; the side panel's copy follows.
#[component]
pub(super) fn FolderRename(folder: PageSummary, class: &'static str, on_done: EventHandler<()>) -> Element {
    let ctx = use_board();
    let id = folder.id;
    rsx! {
        TitleField {
            title: folder.title.clone(),
            label: "Folder name",
            max: MAX_TITLE,
            class,
            on_done: move |next: Option<String>| {
                let mut renaming = ctx.renaming;
                if renaming.peek().is_some_and(|(made, _)| made == id) {
                    renaming.set(None);
                }
                on_done.call(());
                let Some(title) = next else { return };
                let board = ctx.id();
                spawn_forever(async move {
                    let _ = ctx.docs.fetch_and_change::<FolderFile, _>(board, id, |folder| folder.title = title).await;
                });
            },
        }
    }
}

/// Where you are among `space`'s folders (when in one), and the folders
/// in `folder`, as cards that open it. The space's own cards go below,
/// those whose `parent_id` is `folder`.
#[component]
pub(super) fn FolderBar(space: Space, folder: Option<Uuid>, onerror: EventHandler<String>) -> Element {
    let ctx = use_board();
    let all = folders_in(ctx, space.id);
    let here = folder.and_then(|id| all.iter().find(|found| found.id == id).cloned());
    // Gone (in the trash, say): back to the top, once the board's
    // documents are listed.
    let gone = folder.is_some() && here.is_none() && ctx.docs.listed(space.board_id);
    let top = folder_route(ctx, space.id, None);
    use_effect(use_reactive!(|gone| {
        if gone {
            navigator().replace(top.clone());
        }
    }));
    let mut trail = Vec::new();
    let mut at = here.as_ref().and_then(|here| here.parent_id);
    while let Some(up) = at.and_then(|id| all.iter().find(|found| found.id == id)) {
        if trail.len() == all.len() {
            break;
        }
        trail.insert(0, up.clone());
        at = up.parent_id;
    }
    let inside: Vec<PageSummary> = all.iter().filter(|found| found.parent_id == folder).cloned().collect();

    rsx! {
        if here.is_some() || !inside.is_empty() {
            div { class: "fd-bar",
                if let Some(here) = here {
                    nav { class: "fd-crumbs", "aria-label": "Folders",
                        Link { to: folder_route(ctx, space.id, None), "{space.title}" }
                        for up in trail {
                            span { key: "{up.id}", class: "fd-crumb",
                                Icon { paths: icon::CHEVRON_RIGHT, size: 12 }
                                Link { to: folder_route(ctx, space.id, Some(up.id)), "{up.title}" }
                            }
                        }
                        span { class: "fd-crumb fd-crumb-here", "aria-current": "page",
                            Icon { paths: icon::CHEVRON_RIGHT, size: 12 }
                            "{here.title}"
                        }
                    }
                }
                if !inside.is_empty() {
                    div { class: "fd-folders",
                        for found in inside {
                            FolderCard { key: "{found.id}", folder: found, onerror }
                        }
                    }
                }
            }
        }
    }
}

/// A folder among the space's cards: opens it; its ⋯ on hovering or
/// right-clicking it.
#[component]
fn FolderCard(folder: PageSummary, onerror: EventHandler<String>) -> Element {
    let ctx = use_board();
    let id = folder.id;
    let mut renaming = use_signal(|| false);
    let editing = renaming() || (ctx.renaming)() == Some((id, "list"));
    let has_menu = ctx.can_in(folder.space_id, Permission::Edit);
    rsx! {
        div {
            class: "item-card",
            oncontextmenu: move |event| {
                if has_menu && !editing {
                    event.prevent_default();
                    open_menu(&menu_id("card", id));
                }
            },
            if editing {
                div { class: "card fd-card",
                    Icon { paths: icon::FOLDER, size: 18 }
                    FolderRename { folder: folder.clone(), class: "dg-title-input", on_done: move |_| renaming.set(false) }
                }
            } else {
                Link { class: "card fd-card", to: folder_route(ctx, folder.space_id, Some(id)),
                    Icon { paths: icon::FOLDER, size: 18 }
                    span { class: "fd-card-title", "{folder.title}" }
                }
                if has_menu {
                    span { class: "page-actions item-card-actions",
                        FolderMenu { folder: folder.clone(), place: "card", move_to: true,
                            on_rename: move |_| renaming.set(true),
                            onerror,
                        }
                    }
                }
            }
        }
    }
}

/// Which `FolderMenu` is whose, for right-clicking its row or card.
pub(super) fn menu_id(place: &str, folder: Uuid) -> String {
    format!("{place}-folder-{folder}")
}

/// A folder's ⋯: a folder inside it, rename, move (with `move_to`; the
/// side panel drags instead), move to the trash. For members who can edit;
/// the trash for editors and up.
#[component]
pub(super) fn FolderMenu(
    folder: PageSummary,
    place: &'static str,
    #[props(default)] move_to: bool,
    on_rename: EventHandler<()>,
    onerror: EventHandler<String>,
) -> Element {
    let ctx = use_board();
    let id = folder.id;
    let space = folder.space_id;
    let can_delete = ctx.can_in(space, Permission::Delete);
    let open = match use_route::<Route>() {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } => Some(page),
        _ => None,
    };
    let on_trash = move |_| {
        spawn(async move {
            if let Err(err) = super::page_actions::trash(ctx, id, open).await {
                onerror.call(format!("Couldn't move it to the trash: {err}"));
            }
        });
    };
    rsx! {
        Dropdown {
            id: menu_id(place, id),
            class: "page-action",
            label: format!("Rename, move and more: {}", folder.title),
            align_end: place == "card",
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            DropdownAction { onclick: move |_| new_folder(ctx, space, Some(id), if place == "tree" { "tree" } else { "list" }, onerror),
                Icon { paths: icon::FOLDER, size: 16 }
                span { class: "dropdown-item-text", "New folder inside" }
            }
            DropdownAction { onclick: move |_| on_rename.call(()),
                Icon { paths: icon::PENCIL, size: 16 }
                span { class: "dropdown-item-text", "Rename" }
            }
            if move_to {
                MoveTo { space, doc: id, parent: folder.parent_id, onerror, on_moved: |_| {} }
            }
            if can_delete {
                DropdownSeparator {}
                DropdownAction { danger: true, onclick: on_trash,
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "dropdown-item-text", "Move to trash" }
                }
            }
        }
    }
}

/// "Move to" in a document's ⋯: the top of `space` and each of its
/// folders, but where `doc` is now (`parent`) and, for a folder, itself
/// and those in it. Nothing if there's nowhere else. Then `on_moved`.
#[component]
pub(super) fn MoveTo(
    space: Uuid,
    doc: Uuid,
    parent: Option<Uuid>,
    onerror: EventHandler<String>,
    on_moved: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let all = folders_in(ctx, space);
    let mut places: Vec<(Option<Uuid>, String, usize)> = Vec::new();
    if parent.is_some() {
        places.push((None, "Top level".to_owned(), 0));
    }
    for (folder, depth) in tree_rows(&all) {
        if folder.id != doc && Some(folder.id) != parent && !is_ancestor(&all, doc, folder.id) {
            places.push((Some(folder.id), folder.title.clone(), depth));
        }
    }
    if places.is_empty() {
        return rsx! {};
    }
    rsx! {
        DropdownSeparator {}
        DropdownLabel { "Move to" }
        for (to, title, depth) in places {
            DropdownAction { key: "{to:?}", onclick: move |_| move_doc(ctx, doc, to, onerror, on_moved),
                span { class: "fd-move", style: "padding-left: {depth * 12}px;",
                    Icon { paths: if to.is_some() { icon::FOLDER } else { icon::GRID }, size: 16 }
                }
                span { class: "dropdown-item-text", "{title}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn entry(id: u128, parent: Option<u128>, folder: bool) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: String::new(),
            emoji: None,
            is_template: false,
            updated_at: Utc::now(),
            folder,
        }
    }

    #[test]
    fn a_page_is_in_the_folder_above_its_pages() {
        let id = Uuid::from_u128;
        let pages = [entry(1, None, true), entry(2, Some(1), true), entry(3, Some(2), false), entry(4, Some(3), false)];
        assert_eq!(folder_of(&pages, Some(id(3))), Some(id(2)));
        assert_eq!(folder_of(&pages, Some(id(2))), Some(id(2)));
        assert_eq!(folder_of(&pages, None), None);
        assert_eq!(folder_of(&[entry(5, None, false)], Some(id(5))), None);
        // A loop doesn't hang.
        assert_eq!(folder_of(&[entry(6, Some(7), false), entry(7, Some(6), false)], Some(id(6))), None);
    }
}
