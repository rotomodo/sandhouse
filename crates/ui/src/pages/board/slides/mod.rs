//! Slide spaces: presentations, made together and presented.
//!
//! - `/boards/<id>/s/<space>` (`SlidesSpace`, here): the space's
//!   presentations, each as a card with its first slide, and the editor's
//!   ⋯ menu (`PresentationMenu`) on hovering or right-clicking it.
//! - `/boards/<id>/presentations/<presentation>` (`PresentationPage`,
//!   here): one, in the editor (`editor.rs`), which keeps it on the device
//!   as it goes (`device_docs`) and takes in what others change at the
//!   same time.
//! - `…/present` (`PresentPage`, `present.rs`): presenting it, the
//!   presenter view, and following someone else's live presentation
//!   (`live.rs`).
//!
//! Every slide is drawn by `view.rs`, the same at any size.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader,
    folders::{self, FolderBar, MoveTo},
    page::SpaceCrumb,
    pages_space::when_edited,
    space::SpaceIcon,
    space_dialog::SpaceActions,
    use_board,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator, EmptyState, ErrorLine, Loading, Mutation, NotHere,
        TitleField, ago,
        icon::{self, Icon},
        item_links::use_slides_links,
        open_menu, use_mutation,
    },
    device_docs::{DeviceDocs, DocHere, use_device_doc, use_device_docs, use_doc_meta},
    keyed,
    shell::use_me,
    sleep,
};
use models::{
    board::Permission,
    slides::{LiveSession, MAX_TITLE, PRESENTATION, PresentationFile, SlideDoc},
    space::Space,
    space_doc::Kind,
    sync::DocMeta,
};

mod editor;
mod live;
mod present;
mod view;

use editor::SlidesEditor;
pub use present::PresentPage;
pub(crate) use view::SlideView;

/// How often the list and the editor look for live presentations, in
/// milliseconds.
const LIVE_POLL_MS: u32 = 10_000;

/// What's being presented live on the board, looked up now and every
/// `LIVE_POLL_MS`.
fn use_live(board: Uuid) -> Signal<Vec<LiveSession>> {
    let mut live = use_signal(Vec::new);
    use_future(move || async move {
        // Waits first: only the browser wakes up from `sleep`, so the
        // server's render never asks.
        let mut wait = 1;
        loop {
            sleep(wait).await;
            wait = LIVE_POLL_MS;
            if let Ok(now) = api::slides::live_presentations(board).await
                && *live.peek() != now
            {
                live.set(now);
            }
        }
    });
    live
}

/// `/boards/<id>/s/<space>` for a slide space: its presentations, in
/// `folder` if one's open.
#[component]
pub fn SlidesSpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menus.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();
    let live = use_live(board);

    // As they are on this device.
    let docs = use_device_docs();
    let listed = docs.listed(board);
    let mut presentations: Vec<DocMeta> = docs
        .metas(board)
        .into_iter()
        .filter(|meta| meta.space == space_id && meta.kind == PRESENTATION.name() && meta.trashed_at.is_none())
        .collect();
    presentations.sort_by_key(|meta| meta.position);
    let any = !presentations.is_empty();
    presentations.retain(|meta| meta.parent == folder);

    let add = move || {
        let file = PresentationFile { title: "Untitled presentation".into(), doc: SlideDoc::starter() };
        let made = serde_json::to_value(file)
            .map_err(|err| err.to_string())
            .and_then(|value| docs.create(board, space_id, folder, &PRESENTATION, &value));
        match made {
            Ok(presentation) => {
                navigator().push(Route::PresentationPage { id: board, presentation });
            }
            Err(err) => adding.fail(format!("Couldn't add a presentation: {err}")),
        }
    };
    let bare = folder.is_none() && folders::folders_in(ctx, space_id).is_empty();

    let body = if !listed {
        rsx! { Loading {} }
    } else if !any && bare {
        rsx! {
            EmptyState { icon: icon::SLIDES, title: "No presentations yet",
                action: rsx! {
                    if can_edit {
                        button { class: "button button-primary button-small", r#type: "button",
                            onclick: move |_| add(),
                            Icon { paths: icon::PLUS, size: 14 }
                            "New presentation"
                        }
                    }
                },
                "Make slide decks together: pick a layout for each slide and write it in Markdown. "
                "Then present it, and the board can follow along on their own screens."
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            div { class: "sl-cards",
                for presentation in presentations {
                    PresentationCard {
                        key: "{presentation.id}",
                        live: live.read().iter().find(|session| session.presentation == presentation.id).cloned(),
                        presentation,
                        errors: adding,
                        on_change: move |_| docs.refresh(board),
                    }
                }
            }
        }
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| adding.fail(err) }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button",
                        onclick: move |_| add(),
                        Icon { paths: icon::PLUS, size: 14 }
                        "New presentation"
                    }
                }
            },
            SpaceIcon { space: space.clone(), size: 16 }
            span { "{space.title}" }
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A presentation in the space's list, with its ⋯ (`PresentationMenu`) in
/// the corner on hovering it, and on right-clicking it. Renaming it there
/// turns its title into a box to type in; trashing it reloads the list
/// (`on_change`). What goes wrong goes to `errors`.
#[component]
fn PresentationCard(
    presentation: DocMeta,
    live: Option<LiveSession>,
    errors: Mutation,
    on_change: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = use_device_docs();
    let id = presentation.id;
    let mut renaming = use_signal(|| false);
    // Its first slide, for the thumbnail.
    let file = use_device_doc(board, id).and_then(|value| serde_json::from_value::<PresentationFile>(value).ok());
    let title = presentation.title.clone();
    let edited = when_edited(&ago(presentation.updated_at));
    let slides = if presentation.size == 1 { "1 slide".to_owned() } else { format!("{} slides", presentation.size) };
    let theme = file.as_ref().map(|file| file.doc.theme).unwrap_or_default();
    let first = file.and_then(|file| file.doc.slides.into_iter().next());
    let inside = rsx! {
        div { class: "sl-card-thumb",
            match first {
                Some(slide) => rsx! { SlideView { slide, theme } },
                None => rsx! { div { class: "sl-card-empty", "No slides" } },
            }
            if let Some(live) = &live {
                span { class: "sl-live-badge", title: "{live.presenter.display_name()} is presenting it",
                    Icon { paths: icon::LIVE, size: 12 }
                    "Live"
                }
            }
        }
        div { class: "sl-card-text",
            if renaming() {
                TitleField {
                    title: title.clone(),
                    label: "Presentation title",
                    max: MAX_TITLE,
                    class: "sl-title-input",
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        if let Some(next) = next {
                            save_title(docs, board, id, next, errors);
                        }
                    },
                }
            } else {
                span { class: "sl-card-title", "{title}" }
            }
            span { class: "sl-card-meta", "{slides} · Edited {edited}" }
        }
    };
    rsx! {
        div {
            class: "item-card",
            oncontextmenu: move |event| {
                event.prevent_default();
                open_menu(&menu_id("card", id));
            },
            if renaming() {
                div { class: "card sl-card", {inside} }
            } else {
                Link { class: "card sl-card", to: Route::PresentationPage { id: board, presentation: id }, {inside} }
            }
            span { class: "page-actions item-card-actions",
                PresentationMenu {
                    board,
                    presentation: id,
                    space: presentation.space,
                    parent: presentation.parent,
                    title,
                    place: "card",
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            }
        }
    }
}

/// Which `PresentationMenu` is whose: `place` tells the editor's from a
/// card's.
fn menu_id(place: &str, presentation: Uuid) -> String {
    format!("presentation-{place}-{presentation}")
}

/// A presentation's ⋯: rename, duplicate, copy link, move to the trash.
/// The same in the editor's header and on its card in the space's list.
/// Renaming is up to where it is (`on_rename`, then `TitleField`), as is
/// what follows trashing or moving it (`on_trashed`); duplicating opens
/// the copy. Calls run on `menu`, and fail into its error.
#[component]
fn PresentationMenu(
    board: Uuid,
    presentation: Uuid,
    space: Uuid,
    /// The folder it's in, for moving it from a card.
    #[props(default)]
    parent: Option<Uuid>,
    title: String,
    place: &'static str,
    #[props(default)] trashed: bool,
    menu: Mutation,
    on_rename: EventHandler<()>,
    on_trashed: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let docs = use_device_docs();
    let can_edit = ctx.can_in(space, Permission::Edit) && !trashed && ctx.space(space).is_some();
    let can_delete = ctx.can_in(space, Permission::Delete) && !trashed;

    let on_duplicate = move |_| {
        menu.run_as("duplicate it", api::slides::duplicate_presentation(board, presentation), move |copy| {
            ctx.refresh_nav();
            docs.refresh(board);
            navigator().push(Route::PresentationPage { id: board, presentation: copy });
        });
    };
    let on_trash = move |_| {
        menu.run_as("move it to the trash", api::slides::trash_presentation(board, presentation), move |()| {
            ctx.refresh_nav();
            docs.refresh(board);
            on_trashed.call(());
        });
    };

    rsx! {
        Dropdown {
            id: menu_id(place, presentation),
            class: "page-action",
            label: format!("Rename, duplicate and more: {title}"),
            align_end: true,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            // Not in its own header, where it's open already. Trashing
            // brings its own line.
            if place != "head" {
                DropdownNewTab { to: Route::PresentationPage { id: board, presentation } }
                if can_edit {
                    DropdownSeparator {}
                }
            }
            if can_edit {
                DropdownAction { onclick: move |_| on_rename.call(()),
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Rename" }
                }
                DropdownAction { onclick: on_duplicate,
                    Icon { paths: icon::COPY, size: 16 }
                    span { class: "dropdown-item-text", "Duplicate" }
                }
            }
            if can_edit && place == "card" {
                MoveTo { space, doc: presentation, parent, onerror: move |err| menu.fail(err),
                    on_moved: move |_| {
                        docs.refresh(board);
                        on_trashed.call(());
                    },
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
    }
}

/// Gives a presentation a new title, failing into `menu`'s error.
fn save_title(docs: DeviceDocs, board: Uuid, presentation: Uuid, next: String, menu: Mutation) {
    if let Err(err) = docs.change::<PresentationFile, _>(board, presentation, |file| file.title = next) {
        menu.fail(format!("Couldn't rename it: {err}"));
    }
}

/// `/boards/<id>/presentations/<presentation>`: a presentation, to edit and
/// present.
#[component]
pub fn PresentationPage(id: Uuid, presentation: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let docs = use_device_docs();
    let here = use_doc_meta(id, presentation);
    let status = use_signal(String::new);
    // The ⋯ menu's duplicate, trash and restore; it and the rest fail into
    // the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let live = use_live(id);
    let me = use_me().map(|user| user.id);
    // Links in its slides, as the board sees them.
    let doc = docs
        .value(id, presentation)
        .and_then(|value| serde_json::from_value::<PresentationFile>(value).ok())
        .map(|file| file.doc);
    use_slides_links(id, presentation, false, doc.as_ref());

    let found = match here {
        DocHere::Waiting => {
            return rsx! {
                PaneHeader { span { "Presentation" } }
                div { class: "bw-scroll", Loading {} }
            };
        }
        DocHere::Here(found) if found.kind == PRESENTATION.name() => found,
        DocHere::Here(_) | DocHere::Gone => {
            return rsx! {
                PaneHeader { span { "Presentation" } }
                div { class: "bw-scroll",
                    NotHere { icon: icon::SLIDES, noun: "presentation", back: Route::BoardPage { id },
                        hint: "It may have been deleted, or moved somewhere you can't see."
                    }
                }
            };
        }
    };
    let trashed = found.trashed_at.is_some();
    let space_live = ctx.space(found.space).is_some();
    let can_edit = ctx.can_in(found.space, Permission::Edit) && !trashed && space_live;
    let can_delete = ctx.can_in(found.space, Permission::Delete);
    let title = found.title.clone();
    let presentation_id = presentation;
    let space_id = found.space;
    // Someone else presenting it now.
    let presenting = live
        .read()
        .iter()
        .find(|session| session.presentation == presentation_id && Some(session.presenter.id) != me)
        .cloned();

    let on_restore = move |_| {
        menu.run_as("put it back", api::slides::restore_presentation(id, presentation_id), move |()| {
            ctx.refresh_nav();
            docs.refresh(id);
        });
    };
    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if !status().is_empty() {
                    span { class: if status().starts_with("Couldn't") { "sl-status sl-status-error" } else { "sl-status" },
                        role: "status",
                        "{status}"
                    }
                }
                PresentationMenu {
                    board: id,
                    presentation: presentation_id,
                    space: space_id,
                    title: title.clone(),
                    place: "head",
                    trashed,
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| {
                        let to = match ctx.space(space_id) {
                            Some(space) => super::space::space_route(&space),
                            None => Route::BoardPage { id },
                        };
                        navigator().push(to);
                    },
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            if renaming() {
                TitleField {
                    title: title.clone(),
                    label: "Presentation title",
                    max: MAX_TITLE,
                    class: "sl-title-input",
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        if let Some(next) = next {
                            save_title(docs, id, presentation_id, next, menu);
                        }
                    },
                }
            } else if can_edit {
                button { class: "sl-title-button", r#type: "button", title: "Rename", onclick: move |_| renaming.set(true), "{title}" }
            } else {
                span { class: "sl-title-button", "{title}" }
            }
        }
        if trashed {
            div { class: "sl-banner",
                span { "This presentation is in the trash. Put it back to change it." }
                if can_delete {
                    button { class: "button button-ghost button-small", r#type: "button", onclick: on_restore, "Put it back" }
                }
            }
        }
        if let Some(session) = presenting {
            div { class: "sl-banner sl-banner-live",
                span { class: "sl-banner-live-text",
                    Icon { paths: icon::LIVE, size: 14 }
                    "{session.presenter.display_name()} is presenting this"
                }
                Link {
                    class: "button button-primary button-small",
                    to: Route::PresentPage { id, presentation: presentation_id, view: "follow".into(), slide: String::new() },
                    "Follow along"
                }
            }
        }
        if let Some(err) = menu.error() {
            div { class: "sl-banner sl-banner-error", role: "alert",
                span { "{err}" }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| menu.clear(), "Dismiss" }
            }
        }
        // Keyed by whether it can be changed too, so the editor starts over
        // once it's out of the trash.
        {keyed(rsx! { SlidesEditor { key: "{presentation_id}-{can_edit}", board: id, presentation: presentation_id, can_edit, status_out: status } })}
    }
}
