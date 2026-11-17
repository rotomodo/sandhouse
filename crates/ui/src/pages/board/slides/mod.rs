//! Slide spaces: presentations, made together and presented.
//!
//! - `/boards/<id>/s/<space>` (`SlidesSpace`, here): the space's
//!   presentations, each as a card with its first slide, and the editor's
//!   ⋯ menu (`DocMenu`) on hovering or right-clicking it.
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
    doc_space::{
        DocCard, DocMenu, DocPageMissing, DocTitle, DocTrashed, ErrorBanner, NewButton, SpaceHead, back_to_space,
        create_doc, rename_doc, use_space_docs,
    },
    folders::FolderBar,
    page::SpaceCrumb,
    pages_space::when_edited,
    use_board,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, Loading, Mutation, SaveStatusBadge, TitleField, ago,
        icon::{self, Icon},
        item_links::use_slides_links,
        use_mutation,
    },
    device_docs::{DocHere, SaveLine, use_device_doc, use_device_docs, use_doc_meta},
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

/// What a presentation's ⋯ says it holds.
const MENU_LABEL: &str = "Rename, duplicate and more";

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
    let live = use_live(board);
    // As they are on this device.
    let docs = use_device_docs();
    let presentations = use_space_docs(space_id, &PRESENTATION, folder);

    let add = move |_: MouseEvent| {
        let file = PresentationFile { title: "Untitled presentation".into(), doc: SlideDoc::starter() };
        match create_doc(docs, board, space_id, folder, &PRESENTATION, &file) {
            Ok(presentation) => {
                navigator().push(Route::PresentationPage { id: board, presentation });
            }
            Err(err) => adding.fail(format!("Couldn't add a presentation: {err}")),
        }
    };

    let body = if !presentations.listed {
        rsx! { Loading {} }
    } else if presentations.empty {
        rsx! {
            EmptyState { icon: icon::SLIDES, title: "No presentations yet",
                action: rsx! {
                    if can_edit {
                        NewButton { label: "New presentation", onclick: add }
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
                for presentation in presentations.here {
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
        SpaceHead { space: space.clone(), errors: adding,
            actions: rsx! {
                if can_edit {
                    NewButton { label: "New presentation", onclick: add }
                }
            },
        }
        div { class: "bw-scroll",
            ErrorLine { error: adding.error(), class: "feed-note feed-error" }
            {body}
        }
    }
}

/// A presentation in the space's list, with its ⋯ (`DocMenu`) in the
/// corner on hovering it, and on right-clicking it. Renaming it there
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
    let file = use_device_doc::<PresentationFile>(board, id);
    let title = presentation.title.clone();
    let edited = when_edited(&ago(presentation.updated_at));
    let by = presentation.updated_by.and_then(|user| ctx.member_name(user));
    let slides = if presentation.size == 1 { "1 slide".to_owned() } else { format!("{} slides", presentation.size) };
    let theme = file.as_ref().map(|file| file.doc.theme).unwrap_or_default();
    let first = file.and_then(|file| file.doc.slides.into_iter().next());
    rsx! {
        DocCard {
            doc: id,
            route: Route::PresentationPage { id: board, presentation: id },
            class: "card sl-card",
            renaming: renaming(),
            inside: rsx! {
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
                                    rename_doc(docs, board, id, next, errors);
                                }
                            },
                        }
                    } else {
                        span { class: "sl-card-title", "{title}" }
                    }
                    span { class: "sl-card-meta",
                        "{slides} · Edited {edited}"
                        if let Some(by) = by { " by {by}" }
                    }
                }
            },
            menu: rsx! {
                DocMenu {
                    doc: id,
                    space: presentation.space,
                    parent: presentation.parent,
                    title: title.clone(),
                    route: Route::PresentationPage { id: board, presentation: id },
                    place: "card",
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::PresentationPage { id: board, presentation: copy });
                    },
                    menu: errors,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| on_change.call(()),
                }
            },
        }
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
    let status = use_signal(SaveLine::default);
    // The ⋯ menu's duplicate, and the rest; they fail into the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let live = use_live(id);
    let me = use_me().map(|user| user.id);
    // Links in its slides, as the board sees them.
    let doc = docs.value::<PresentationFile>(id, presentation).map(|file| file.doc);
    use_slides_links(id, presentation, false, doc.as_ref());

    let found = match here {
        DocHere::Here(found) if found.kind == PRESENTATION.name() => found,
        here => {
            let gone = !matches!(here, DocHere::Waiting);
            return rsx! { DocPageMissing { heading: "Presentation", noun: "presentation", icon: icon::SLIDES, gone } };
        }
    };
    let can_edit = ctx.can_change(&found);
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

    rsx! {
        document::Title { "{title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SaveStatusBadge { line: status(), class: "sl-status" }
                DocMenu {
                    doc: presentation_id,
                    space: space_id,
                    title: title.clone(),
                    route: Route::PresentationPage { id, presentation: presentation_id },
                    place: "head",
                    trashed: found.trashed_at.is_some(),
                    label: MENU_LABEL,
                    on_duplicated: move |copy| {
                        navigator().push(Route::PresentationPage { id, presentation: copy });
                    },
                    menu,
                    on_rename: move |_| renaming.set(true),
                    on_trashed: move |_| back_to_space(ctx, space_id),
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            DocTitle {
                title: title.clone(),
                label: "Presentation title",
                max: MAX_TITLE,
                can_edit,
                renaming,
                class: "sl-title-button",
                input_class: "sl-title-input",
                on_rename: move |next| rename_doc(docs, id, presentation_id, next, menu),
            }
        }
        if let Some(at) = found.trashed_at {
            DocTrashed { board: id, doc: presentation_id, at, can_delete, noun: "presentation", delete_prompt: "Delete it and its slides for good?" }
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
        ErrorBanner { mutation: menu, class: "sl-banner sl-banner-error" }
        // Keyed by whether it can be changed too, so the editor starts over
        // once it's out of the trash.
        {keyed(rsx! { SlidesEditor { key: "{presentation_id}-{can_edit}", board: id, presentation: presentation_id, can_edit, status_out: status } })}
    }
}
