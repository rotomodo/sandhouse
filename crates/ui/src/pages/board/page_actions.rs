//! What you can do to a page from a list of them, Notion style: a + for a
//! page inside it and a ⋯ menu (rename, duplicate, copy link, a new page
//! inside it from a template, making it a template, who sees it
//! (`visibility::open_page`), making a wiki's page its home, move to the
//! trash), shown on hovering its row, and
//! on right-clicking it (`menu_id`). Used by the side panel's trees and
//! by the pages list (`pages_space.rs`). Only for members who can edit;
//! Move to trash only for editors and up.

use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{BoardCtx, dnd::is_ancestor, new_page, space::space_route, templates, use_board, visibility};
use models::{
    board::Permission,
    page::{Page, PageSummary},
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator,
        icon::{self, Icon},
    },
    copy_link, error_text, sleep,
};

/// How long the ⋯ shows a tick after Copy link, in milliseconds.
const COPIED_MS: u32 = 1_500;

/// The + and ⋯ for `page`. `place` tells this list's menus from another's
/// on the same screen (the side panel and the pages list both show a
/// page). Rename is up to the row (`on_rename`, then `RenameField`), and
/// what goes wrong goes to `onerror`.
#[component]
pub(super) fn PageActions(
    page: PageSummary,
    place: &'static str,
    on_rename: EventHandler<()>,
    onerror: EventHandler<String>,
) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let open = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } => Some(page),
        _ => None,
    };
    let mut copied = use_signal(|| false);
    let can_delete = ctx.can_in(page.space_id, Permission::Delete);
    // A wiki's page that isn't its home yet, for those who change the
    // wiki's settings.
    let can_be_home = ctx.space(page.space_id).is_some_and(|space| {
        space.kind.reads_as_wiki() && space.home_page != Some(page.id) && ctx.can_in(space.id, Permission::Spaces)
    });
    // Who sees it: only where there's someone fewer to limit it to.
    let can_limit = visibility::can_limit(ctx, &page);
    let id = page.id;
    let space = page.space_id;
    let title = page.display_title().to_owned();

    let add = move |_| {
        spawn(async move {
            if let Err(err) = new_page(ctx, space, Some(id)).await {
                onerror.call(format!("Couldn't add a page: {err}"));
            }
        });
    };
    let on_duplicate = move |_| {
        spawn(async move {
            if let Err(err) = duplicate(ctx, id).await {
                onerror.call(format!("Couldn't duplicate it: {err}"));
            }
        });
    };
    let on_copy = move |_| {
        spawn(async move {
            let link = Route::PageView { id: ctx.id(), page: id };
            if copy_link(&link).await {
                copied.set(true);
                sleep(COPIED_MS).await;
                copied.set(false);
            } else {
                onerror.call("Couldn't copy the link; copy it from the address bar instead".to_owned());
            }
        });
    };
    let on_home = move |_| {
        spawn(async move {
            match api::spaces::set_wiki_home(ctx.id(), space, Some(id)).await {
                Ok(()) => ctx.fetch_nav().await,
                Err(err) => onerror.call(format!("Couldn't make it the home page: {}", error_text(&err))),
            }
        });
    };
    let is_template = page.is_template;
    let on_template = move |_| {
        spawn(async move {
            if let Err(err) = set_template(ctx, id, !is_template).await {
                onerror.call(format!("Couldn't change that: {err}"));
            }
        });
    };
    let on_trash = move |_| {
        spawn(async move {
            if let Err(err) = trash(ctx, id, open).await {
                onerror.call(format!("Couldn't move it to the trash: {err}"));
            }
        });
    };

    rsx! {
        span { class: "page-actions",
            Dropdown {
                id: menu_id(place, id),
                class: if copied() { "page-action page-action-done" } else { "page-action" },
                label: if copied() { "Link copied".to_owned() } else { format!("Rename, duplicate and more: {title}") },
                trigger: rsx! {
                    Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 }
                },
                DropdownAction { onclick: move |_| on_rename.call(()),
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Rename" }
                }
                DropdownAction { onclick: on_duplicate,
                    Icon { paths: icon::COPY, size: 16 }
                    span { class: "dropdown-item-text", "Duplicate" }
                }
                DropdownAction { onclick: on_copy,
                    Icon { paths: icon::LINK, size: 16 }
                    span { class: "dropdown-item-text", "Copy link" }
                }
                DropdownSeparator {}
                DropdownAction { onclick: move |_| templates::open(ctx, space, Some(id)),
                    Icon { paths: icon::PLUS, size: 16 }
                    span { class: "dropdown-item-text", "New page from template…" }
                }
                DropdownAction { onclick: on_template,
                    Icon { paths: icon::TEMPLATE, size: 16 }
                    span { class: "dropdown-item-text",
                        if is_template { "Stop using as template" } else { "Use as template" }
                    }
                }
                if can_limit {
                    DropdownAction { onclick: move |_| visibility::open_page(ctx, page.clone()),
                        Icon { paths: icon::LOCK, size: 16 }
                        span { class: "dropdown-item-text", "Visibility…" }
                    }
                }
                if can_be_home {
                    DropdownAction { onclick: on_home,
                        Icon { paths: icon::HOME, size: 16 }
                        span { class: "dropdown-item-text", "Set as wiki home" }
                    }
                }
                if can_delete {
                    DropdownSeparator {}
                    DropdownAction { danger: true, onclick: on_trash,
                        Icon { paths: icon::TRASH, size: 16 }
                        span { class: "dropdown-item-text", "Move to trash" }
                    }
                }
            }
            button {
                class: "page-action",
                r#type: "button",
                title: "Add a page inside",
                "aria-label": "Add a page inside {title}",
                onclick: add,
                Icon { paths: icon::PLUS, size: 16 }
            }
        }
    }
}

/// Which `PageActions` menu is whose, for opening it on right-clicking the
/// row (`open_menu`).
pub(super) fn menu_id(place: &str, page: Uuid) -> String {
    format!("{place}-page-{page}")
}

/// The page's title as a box to type a new one in, in place of its link:
/// Enter or clicking away saves, Esc doesn't. The list shows the new title
/// at once, and goes back to the old one if the save fails.
#[component]
pub(super) fn RenameField(page: PageSummary, class: &'static str, on_done: EventHandler<()>) -> Element {
    let ctx = use_board();
    let mut draft = use_signal(|| page.title.clone());
    let mut finished = use_signal(|| false);
    let id = page.id;
    // A signal, so `finish` stays `Copy` for the handlers below.
    let before = use_signal(|| page.title.clone());

    let mut finish = move |save: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let title = draft.peek().trim().to_owned();
        if save && title != *before.peek() && Page::validate(&title, "").is_ok() {
            rename(ctx, id, title);
        }
        on_done.call(());
    };

    rsx! {
        input {
            class,
            r#type: "text",
            value: "{draft}",
            placeholder: "Untitled",
            maxlength: Page::MAX_TITLE as i64,
            "aria-label": "Page title",
            onmounted: move |event| async move {
                let _ = event.set_focus(true).await;
                document::eval("document.activeElement?.select?.();");
            },
            oninput: move |event| draft.set(event.value()),
            onkeydown: move |event| match event.key() {
                Key::Enter => {
                    event.prevent_default();
                    finish(true);
                }
                Key::Escape => finish(false),
                _ => {}
            },
            onblur: move |_| finish(true),
        }
    }
}

/// Saves a new title, showing it in the tree straight away. Outlives the
/// box it was typed in, which is gone by the time this finishes.
fn rename(ctx: BoardCtx, id: Uuid, title: String) {
    let mut nav = ctx.nav;
    if let Some(page) = nav.write().pages.iter_mut().find(|page| page.id == id) {
        page.title = title.clone();
    }
    let board = ctx.id();
    spawn_forever(async move {
        let _ = api::pages::rename_page(board, id, title).await;
        // The server's copy either way: the new title and edited time, or
        // the old title back if it failed.
        ctx.fetch_nav().await;
    });
}

/// Makes the page a template or not, showing it in the tree straight away
/// (and back as it was if that fails).
async fn set_template(ctx: BoardCtx, id: Uuid, template: bool) -> Result<(), String> {
    let mut nav = ctx.nav;
    if let Some(page) = nav.write().pages.iter_mut().find(|page| page.id == id) {
        page.is_template = template;
    }
    let done = api::pages::set_page_template(ctx.id(), id, template).await.map_err(|err| error_text(&err));
    if done.is_err() {
        ctx.fetch_nav().await;
    }
    done
}

/// Copies the page, with the pages under it, and opens the copy.
async fn duplicate(ctx: BoardCtx, id: Uuid) -> Result<(), String> {
    let board = ctx.id();
    let copy = api::pages::duplicate_page(board, id).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    navigator().push(Route::PageView { id: board, page: copy });
    Ok(())
}

/// Moves the page, with the pages under it, to the trash. If the open page
/// (`open`) went with it, goes to the page it was in, or its space.
pub(super) async fn trash(ctx: BoardCtx, id: Uuid, open: Option<Uuid>) -> Result<(), String> {
    let board = ctx.id();
    let (gone, parent, space) = {
        let nav = ctx.nav.peek();
        let gone = open.is_some_and(|open| open == id || is_ancestor(&nav.pages, id, open));
        let page = nav.pages.iter().find(|page| page.id == id);
        (gone, page.and_then(|page| page.parent_id), page.map(|page| page.space_id))
    };
    api::pages::trash_page(board, id).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    if gone {
        let space = space.and_then(|space| ctx.space(space));
        navigator().push(match (parent, space) {
            (Some(parent), _) => Route::PageView { id: board, page: parent },
            (None, Some(space)) => space_route(&space),
            (None, None) => Route::BoardPage { id: board },
        });
    }
    Ok(())
}
