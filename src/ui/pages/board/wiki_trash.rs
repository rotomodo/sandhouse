//! `/boards/<id>/pages/trash`: the board's pages in the trash, to put back
//! or delete for good, and what a page in the trash shows when it's opened
//! (`TrashedView`), read-only. Pages go there from their ⋯ menu
//! (`page_actions.rs`) or their own page.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, use_board, wiki::when_edited};
use crate::{
    api,
    models::page::{Page, TrashedPage},
    ui::{
        Route,
        components::{
            Markdown, ago,
            icon::{self, Icon},
        },
        error_text,
    },
};

#[component]
pub fn WikiTrash(id: Uuid) -> Element {
    let ctx = use_board();
    let mut loaded = use_server_future(use_reactive!(|id| async move {
        api::pages::trashed_pages(id).await.map_err(|err| error_text(&err))
    }))?;
    let error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't open the trash: {err}" } },
        Some(Ok(pages)) if pages.is_empty() => rsx! {
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::TRASH, size: 24 } }
                h2 { "The trash is empty" }
                p { "Pages moved to the trash wait here, with the pages under them, until they're put back or deleted for good." }
            }
        },
        Some(Ok(pages)) => rsx! {
            ul { class: "wk-list", "aria-label": "Pages in the trash",
                for page in pages.clone() {
                    TrashRow { key: "{page.id}", page, error, on_change: move |_| loaded.restart() }
                }
            }
        },
    };

    rsx! {
        document::Title { "Trash · {board_name} · SandHouse" }
        PaneHeader {
            Link { class: "wk-crumb", to: Route::Wiki { id },
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-crumb-label", "Pages" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::TRASH, size: 16 }
                span { class: "wk-crumb-label", "Trash" }
            }
        }
        div { class: "bw-scroll",
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            {body}
        }
    }
}

/// One page in the trash: its title (opening it, read-only), who trashed it
/// when, and Restore and Delete, which asks first.
#[component]
fn TrashRow(page: TrashedPage, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = page.id;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let title = page.display_title().to_owned();
    let meta = trashed_line(&page);

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match restore(ctx, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't put it back: {err}"))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::pages::delete_page(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            Link { class: "wk-row-link", to: Route::WikiPage { id: board, page: id },
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-trash-text",
                    span { class: if page.title.is_empty() { "wk-row-title wk-untitled" } else { "wk-row-title" }, "{title}" }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            span { class: "wk-trash-actions",
                if confirming() {
                    span { class: "wk-confirm", "{delete_prompt(page.inside)}" }
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                        if busy() { "Deleting…" } else { "Delete" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                } else {
                    button { class: "button button-ghost button-small", r#type: "button", disabled: busy(), onclick: restore,
                        Icon { paths: icon::RESTORE, size: 14 }
                        "Restore"
                    }
                    button {
                        class: "wk-icon-button wk-delete",
                        r#type: "button",
                        title: "Delete for good",
                        "aria-label": "Delete {title} for good",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
        }
    }
}

/// A page in the trash, opened: what it says, with Restore and Delete for
/// good on top. `on_restored` reloads it, to edit again.
#[component]
pub(super) fn TrashedView(page: Page, on_restored: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = page.id;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let title = page.display_title().to_owned();
    let board_name = ctx.board.read().name.clone();
    let when = page.trashed_at.map(|at| when_edited(&ago(at))).unwrap_or_default();

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match restore(ctx, id).await {
                Ok(()) => on_restored.call(()),
                Err(err) => error.set(Some(format!("Couldn't put it back: {err}"))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::pages::delete_page(board, id).await {
                Ok(()) => {
                    navigator().replace(Route::WikiTrash { id: board });
                }
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        document::Title { "{title} (in the trash) · {board_name} · SandHouse" }
        PaneHeader {
            Link { class: "wk-crumb", to: Route::Wiki { id: board },
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-crumb-label", "Pages" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            Link { class: "wk-crumb", to: Route::WikiTrash { id: board },
                span { class: "wk-crumb-label", "Trash" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{title}" }
            }
        }
        div { class: "bw-scroll",
            div { class: "wk-trashed-banner", role: "status",
                Icon { paths: icon::TRASH, size: 16 }
                span { class: "wk-trashed-text", "This page was moved to the trash {when}." }
                if confirming() {
                    span { class: "wk-confirm", "Delete it for good?" }
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(), onclick: delete,
                        if busy() { "Deleting…" } else { "Delete" }
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(false), "Cancel" }
                } else {
                    button { class: "button button-primary button-small", r#type: "button", disabled: busy(), onclick: restore,
                        Icon { paths: icon::RESTORE, size: 14 }
                        "Restore"
                    }
                    button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| confirming.set(true),
                        "Delete for good"
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error wk-list-error", role: "alert", "{err}" }
            }
            article { class: "wk-doc",
                h1 { class: if page.title.is_empty() { "wk-title wk-title-static wk-untitled" } else { "wk-title wk-title-static" }, "{title}" }
                div { class: "wk-body", Markdown { source: page.body.clone(), empty: "This page was empty." } }
            }
        }
    }
}

/// Takes the page out of the trash and puts it back in the side panel.
async fn restore(ctx: super::BoardCtx, id: Uuid) -> Result<(), String> {
    api::pages::restore_page(ctx.id(), id).await.map_err(|err| error_text(&err))?;
    ctx.fetch_nav().await;
    Ok(())
}

/// "Trashed 5m ago by maya, with 2 pages inside".
fn trashed_line(page: &TrashedPage) -> String {
    let mut line = format!("Trashed {}", when_edited(&ago(page.trashed_at)));
    if let Some(by) = &page.trashed_by {
        line.push_str(&format!(" by {}", by.display_name()));
    }
    match page.inside {
        0 => {}
        1 => line.push_str(", with 1 page inside"),
        n => line.push_str(&format!(", with {n} pages inside")),
    }
    line
}

/// What Delete asks first.
fn delete_prompt(inside: i64) -> String {
    match inside {
        0 => "Delete for good?".to_owned(),
        1 => "Delete it and the page inside for good?".to_owned(),
        n => format!("Delete it and the {n} pages inside for good?"),
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::models::user::PublicUser;

    fn trashed(inside: i64, by: Option<&str>) -> TrashedPage {
        TrashedPage {
            id: Uuid::nil(),
            title: "Levels".to_owned(),
            trashed_at: Utc::now(),
            trashed_by: by.map(|name| PublicUser { id: Uuid::nil(), username: Some(name.to_owned()), avatar_url: None }),
            inside,
        }
    }

    #[test]
    fn the_trash_says_who_when_and_whats_inside() {
        assert_eq!(trashed_line(&trashed(0, Some("maya"))), "Trashed just now by maya");
        assert_eq!(trashed_line(&trashed(1, None)), "Trashed just now, with 1 page inside");
        assert_eq!(trashed_line(&trashed(3, Some("maya"))), "Trashed just now by maya, with 3 pages inside");
        assert_eq!(delete_prompt(0), "Delete for good?");
        assert_eq!(delete_prompt(2), "Delete it and the 2 pages inside for good?");
    }
}
