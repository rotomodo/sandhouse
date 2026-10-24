//! `/boards/<id>/trash`: the board's spaces, pages, decks, diagrams and work items
//! in the trash, to put back or delete for good (editors and up; everyone
//! else just sees them), and what a page in the trash shows when it's
//! opened (`TrashedView`), read-only. Spaces go there from their ⋯ menu
//! (`space_dialog.rs`), pages from theirs (`page_actions.rs`) or their own
//! page, decks from their own page (`study/deck.rs`), diagrams from theirs
//! (`diagram/mod.rs`), work items from
//! theirs (`work_item.rs`), and spaces, pages and work items by being
//! dragged onto the side panel's Trash. A space takes everything in it
//! along, so what's in a trashed space isn't listed on its own.

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, space::SpaceIcon, use_board, work_items::StateIcon};
use crate::{
    api,
    models::{
        board::Permission,
        diagram::TrashedDiagram,
        page::{Page, TrashedPage},
        space::{Space, TrashedSpace},
        study::TrashedDeck,
        user::PublicUser,
        work_item::TrashedWorkItem,
    },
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
pub fn Trash(id: Uuid) -> Element {
    let ctx = use_board();
    // Refetched when something's dropped on the side panel's Trash.
    let thrown = (ctx.trashed)();
    let mut loaded = use_server_future(use_reactive!(|id, thrown| async move {
        let _ = thrown;
        let spaces = api::spaces::trashed_spaces(id).await.map_err(|err| error_text(&err))?;
        let pages = api::pages::trashed_pages(id).await.map_err(|err| error_text(&err))?;
        let items = api::work_items::trashed_work_items(id).await.map_err(|err| error_text(&err))?;
        let decks = api::study::trashed_decks(id).await.map_err(|err| error_text(&err))?;
        let diagrams = api::diagrams::trashed_diagrams(id).await.map_err(|err| error_text(&err))?;
        Ok::<_, String>((spaces, pages, items, decks, diagrams))
    }))?;
    let error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't open the trash: {err}" } },
        Some(Ok((spaces, pages, items, decks, diagrams)))
            if spaces.is_empty() && pages.is_empty() && items.is_empty() && decks.is_empty() && diagrams.is_empty() =>
        {
            rsx! {
            div { class: "wk-empty",
                span { class: "wk-empty-icon", Icon { paths: icon::TRASH, size: 24 } }
                h2 { "The trash is empty" }
                p {
                    "Spaces, pages, decks, diagrams and work items moved to the trash wait here until they're put back or deleted for good. "
                    "Drag one onto Trash in the side panel to move it here."
                }
            }
            }
        }
        Some(Ok((spaces, pages, items, decks, diagrams))) => rsx! {
            if !spaces.is_empty() {
                h2 { class: "wk-trash-head", "Spaces" }
                ul { class: "wk-list", "aria-label": "Spaces in the trash",
                    for space in spaces.clone() {
                        SpaceTrashRow { key: "{space.id}", space, error, on_change: move |_| loaded.restart() }
                    }
                }
            }
            if !pages.is_empty() {
                h2 { class: "wk-trash-head", "Pages" }
                ul { class: "wk-list", "aria-label": "Pages in the trash",
                    for page in pages.clone() {
                        TrashRow { key: "{page.id}", page, error, on_change: move |_| loaded.restart() }
                    }
                }
            }
            if !decks.is_empty() {
                h2 { class: "wk-trash-head", "Decks" }
                ul { class: "wk-list", "aria-label": "Decks in the trash",
                    for deck in decks.clone() {
                        DeckTrashRow { key: "{deck.id}", deck, error, on_change: move |_| loaded.restart() }
                    }
                }
            }
            if !diagrams.is_empty() {
                h2 { class: "wk-trash-head", "Diagrams" }
                ul { class: "wk-list", "aria-label": "Diagrams in the trash",
                    for diagram in diagrams.clone() {
                        DiagramTrashRow { key: "{diagram.id}", diagram, error, on_change: move |_| loaded.restart() }
                    }
                }
            }
            if !items.is_empty() {
                h2 { class: "wk-trash-head", "Work items" }
                ul { class: "wk-list", "aria-label": "Work items in the trash",
                    for item in items.clone() {
                        ItemTrashRow { key: "{item.number}", item, error, on_change: move |_| loaded.restart() }
                    }
                }
            }
        },
    };

    rsx! {
        document::Title { "Trash · {board_name} · SandHouse" }
        PaneHeader {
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

/// One space in the trash: its icon and title, who trashed it when, and
/// Restore and Delete, which asks first.
#[component]
fn SpaceTrashRow(space: TrashedSpace, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = space.id;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let meta = trashed_line(space.trashed_at, space.trashed_by.as_ref(), 0);
    let shown = Space {
        id,
        board_id: board,
        kind: space.kind,
        title: space.title.clone(),
        emoji: space.emoji.clone(),
        is_public: false,
        private: space.private,
        created_by: None,
        count: 0,
    };

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::spaces::restore_space(board, id).await {
                Ok(()) => {
                    ctx.fetch_nav().await;
                    on_change.call(());
                }
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::spaces::delete_space(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            div { class: "wk-row-link",
                SpaceIcon { space: shown, size: 16 }
                span { class: "wk-trash-text",
                    span { class: "wk-row-title",
                        "{space.title}"
                        span { class: "wk-trash-kind", " · {space.kind.label()}" }
                    }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            if space.private || ctx.can(Permission::Delete) {
                span { class: "wk-trash-actions",
                    if confirming() {
                        span { class: "wk-confirm", "Delete it and everything in it for good?" }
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
                            "aria-label": "Delete {space.title} for good",
                            onclick: move |_| confirming.set(true),
                            Icon { paths: icon::TRASH, size: 16 }
                        }
                    }
                }
            }
        }
    }
}

/// One deck in the trash: its title (opening it, read-only), how many
/// cards, who trashed it when, and Restore and Delete, which asks first.
#[component]
fn DeckTrashRow(deck: TrashedDeck, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = deck.id;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let cards = if deck.cards == 1 { "1 card".to_owned() } else { format!("{} cards", deck.cards) };
    let meta = format!("{cards} · {}", trashed_line(deck.trashed_at, deck.trashed_by.as_ref(), 0));

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::restore_deck(board, id).await {
                Ok(()) => {
                    ctx.refresh_nav();
                    on_change.call(());
                }
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::study::delete_deck(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            Link { class: "wk-row-link", to: Route::DeckPage { id: board, deck: id },
                Icon { paths: icon::DECK, size: 16 }
                span { class: "wk-trash-text",
                    span { class: "wk-row-title", "{deck.title}" }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            span { class: "wk-trash-actions", hidden: !ctx.can_in(deck.space_id, Permission::Delete),
                if confirming() {
                    span { class: "wk-confirm", "Delete it and its cards for good?" }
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
                        "aria-label": "Delete {deck.title} for good",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
        }
    }
}

/// One diagram in the trash: its title (opening it, read-only), its space,
/// who trashed it when, and Restore and Delete, which asks first.
#[component]
fn DiagramTrashRow(diagram: TrashedDiagram, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = diagram.id;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let meta = format!("in {} · {}", diagram.space_title, trashed_line(diagram.trashed_at, diagram.trashed_by.as_ref(), 0));

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::diagrams::restore_diagram(board, id).await {
                Ok(()) => {
                    ctx.refresh_nav();
                    on_change.call(());
                }
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::diagrams::delete_diagram(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            Link { class: "wk-row-link", to: Route::DiagramPage { id: board, diagram: id },
                Icon { paths: icon::DIAGRAM, size: 16 }
                span { class: "wk-trash-text",
                    span { class: "wk-row-title", "{diagram.title}" }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            span { class: "wk-trash-actions", hidden: !ctx.can_in(diagram.space_id, Permission::Delete),
                if confirming() {
                    span { class: "wk-confirm", "Delete this diagram for good?" }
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
                        "aria-label": "Delete {diagram.title} for good",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
        }
    }
}

/// One work item in the trash: its number and title (opening it), who
/// trashed it when, and Restore and Delete, which asks first.
#[component]
fn ItemTrashRow(item: TrashedWorkItem, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let number = item.number;
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let meta = trashed_line(item.trashed_at, item.trashed_by.as_ref(), 0);

    let restore = move |_| {
        busy.set(true);
        spawn(async move {
            match api::work_items::restore_work_item(board, number).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't put it back: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn(async move {
            match api::work_items::delete_work_item(board, number).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
            confirming.set(false);
        });
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            Link { class: "wk-row-link", to: Route::WorkItemPage { id: board, number },
                StateIcon { state: item.state, size: 16 }
                span { class: "wk-trash-text",
                    span { class: "wk-row-title",
                        span { class: "wk-trash-number", "#{number}" }
                        "{item.title}"
                    }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            span { class: "wk-trash-actions", hidden: !ctx.can_in(item.space_id, Permission::Delete),
                if confirming() {
                    span { class: "wk-confirm", "Delete for good?" }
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
                        "aria-label": "Delete #{number} for good",
                        onclick: move |_| confirming.set(true),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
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
    let meta = trashed_line(page.trashed_at, page.trashed_by.as_ref(), page.inside);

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
            Link { class: "wk-row-link", to: Route::PageView { id: board, page: id },
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-trash-text",
                    span { class: if page.title.is_empty() { "wk-row-title wk-untitled" } else { "wk-row-title" }, "{title}" }
                    span { class: "wk-row-when", "{meta}" }
                }
            }
            span { class: "wk-trash-actions", hidden: !ctx.can_in(page.space_id, Permission::Delete),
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
                    navigator().replace(Route::Trash { id: board });
                }
                Err(err) => error.set(Some(format!("Couldn't delete it: {}", error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        document::Title { "{title} (in the trash) · {board_name} · SandHouse" }
        PaneHeader {
            SpaceCrumb { space: page.space_id }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            Link { class: "wk-crumb", to: Route::Trash { id: board },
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
                if !ctx.can_in(page.space_id, Permission::Delete) {
                } else if confirming() {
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
fn trashed_line(at: DateTime<Utc>, by: Option<&PublicUser>, inside: i64) -> String {
    let mut line = format!("Trashed {}", when_edited(&ago(at)));
    if let Some(by) = by {
        line.push_str(&format!(" by {}", by.display_name()));
    }
    match inside {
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
    use super::*;

    fn maya() -> PublicUser {
        PublicUser { id: Uuid::nil(), username: Some("maya".to_owned()), avatar_url: None }
    }

    #[test]
    fn the_trash_says_who_when_and_whats_inside() {
        let now = Utc::now();
        assert_eq!(trashed_line(now, Some(&maya()), 0), "Trashed just now by maya");
        assert_eq!(trashed_line(now, None, 1), "Trashed just now, with 1 page inside");
        assert_eq!(trashed_line(now, Some(&maya()), 3), "Trashed just now by maya, with 3 pages inside");
        assert_eq!(delete_prompt(0), "Delete for good?");
        assert_eq!(delete_prompt(2), "Delete it and the 2 pages inside for good?");
    }
}
