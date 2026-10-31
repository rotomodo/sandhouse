//! Slide spaces: presentations, made together and presented.
//!
//! - `/boards/<id>/s/<space>` (`SlidesSpace`, here): the space's
//!   presentations, each as a card with its first slide.
//! - `/boards/<id>/presentations/<presentation>` (`PresentationPage`,
//!   here): one, in the editor (`editor.rs`), which saves by itself and
//!   takes in what others change at the same time.
//! - `…/present` (`PresentPage`, `present.rs`): presenting it, the
//!   presenter view, and following someone else's live presentation
//!   (`live.rs`).
//!
//! Every slide is drawn by `view.rs`, the same at any size.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{PaneHeader, page::SpaceCrumb, pages_space::when_edited, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use models::{
    board::Permission,
    slides::{LiveSession, MAX_TITLE, PresentationSummary, validate_title},
    space::Space,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownSeparator, EmptyState, ErrorLine, LoadError, Loading, ago,
        icon::{self, Icon},
        item_links::use_slides_links,
        use_mutation,
    },
    copy_link, error_text, keyed,
    shell::use_me,
    sleep,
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

/// `/boards/<id>/s/<space>` for a slide space: its presentations.
#[component]
pub fn SlidesSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    // Adding one; also what goes wrong in the ⋯ menu.
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();
    let live = use_live(board);

    let loaded = use_server_future(use_reactive!(|(board, space_id)| async move {
        api::slides::slide_space(board, space_id).await.map_err(|err| error_text(&err))
    }))?;

    let add = move || {
        adding.run_as("add a presentation", api::slides::create_presentation(board, space_id, String::new()), move |presentation| {
            ctx.refresh_nav();
            navigator().push(Route::PresentationPage { id: board, presentation });
        });
    };

    let body = match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open this space", err } },
        Some(Ok(presentations)) if presentations.is_empty() => rsx! {
            EmptyState { icon: icon::SLIDES, title: "No presentations yet",
                action: rsx! {
                    if can_edit {
                        button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
                            onclick: move |_| add(),
                            Icon { paths: icon::PLUS, size: 14 }
                            "New presentation"
                        }
                    }
                },
                "Make slide decks together: pick a layout for each slide and write it in Markdown. "
                "Then present it, and the board can follow along on their own screens."
            }
        },
        Some(Ok(presentations)) => rsx! {
            div { class: "sl-cards",
                for presentation in presentations.clone() {
                    PresentationCard {
                        key: "{presentation.id}",
                        live: live.read().iter().find(|session| session.presentation == presentation.id).cloned(),
                        presentation,
                    }
                }
            }
        },
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| adding.fail(err) }
                if can_edit {
                    button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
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

#[component]
fn PresentationCard(presentation: PresentationSummary, live: Option<LiveSession>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let edited = when_edited(&ago(presentation.updated_at));
    let by = presentation.updated_by.as_ref().and_then(|user| user.username.clone());
    let slides = if presentation.slide_count == 1 { "1 slide".to_owned() } else { format!("{} slides", presentation.slide_count) };
    let theme = presentation.theme;
    rsx! {
        Link { class: "card sl-card", to: Route::PresentationPage { id: board, presentation: presentation.id },
            div { class: "sl-card-thumb",
                match presentation.first.clone() {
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
                span { class: "sl-card-title", "{presentation.title}" }
                span { class: "sl-card-meta",
                    "{slides} · Edited {edited}"
                    if let Some(by) = by { " by {by}" }
                }
            }
        }
    }
}

/// `/boards/<id>/presentations/<presentation>`: a presentation, to edit and
/// present.
#[component]
pub fn PresentationPage(id: Uuid, presentation: Uuid) -> Element {
    let ctx = use_board();
    let board_name = ctx.board.read().name.clone();
    let mut reload = use_signal(|| 0u32);
    let loaded = use_server_future(use_reactive!(|(id, presentation)| async move {
        let _ = reload();
        api::slides::get_presentation(id, presentation).await.map_err(|err| error_text(&err))
    }))?;
    let status = use_signal(String::new);
    // The ⋯ menu's duplicate, trash and restore; it and the rest fail into
    // the banner.
    let menu = use_mutation();
    let mut renaming = use_signal(|| false);
    let mut title_now = use_signal(|| None::<String>);
    let live = use_live(id);
    let me = use_me().map(|user| user.id);
    // Links in its slides, as the board sees them.
    let doc = loaded.read().as_ref().and_then(|found| found.as_ref().ok()).map(|found| found.doc.clone());
    use_slides_links(id, presentation, false, doc.as_ref());

    let found = loaded.read().clone();
    let found = match found {
        None => {
            return rsx! {
                PaneHeader { span { "Presentation" } }
                div { class: "bw-scroll", Loading {} }
            };
        }
        Some(Err(err)) => {
            return rsx! {
                PaneHeader { span { "Presentation" } }
                div { class: "bw-scroll", LoadError { what: "open this presentation", err } }
            };
        }
        Some(Ok(found)) => found,
    };
    let trashed = found.trashed_at.is_some();
    let space_live = ctx.space(found.space_id).is_some();
    let can_edit = ctx.can_in(found.space_id, Permission::Edit) && !trashed && space_live;
    let can_delete = ctx.can_in(found.space_id, Permission::Delete);
    let title = title_now().unwrap_or_else(|| found.title.clone());
    let presentation_id = found.id;
    let space_id = found.space_id;
    // Someone else presenting it now.
    let presenting = live.read().iter().find(|session| session.presentation == presentation_id && Some(session.presenter.id) != me).cloned();

    let on_duplicate = move |_| {
        menu.run_as("duplicate it", api::slides::duplicate_presentation(id, presentation_id), move |copy| {
            navigator().push(Route::PresentationPage { id, presentation: copy });
        });
    };
    let on_trash = move |_| {
        menu.run_as("move it to the trash", api::slides::trash_presentation(id, presentation_id), move |()| {
            ctx.refresh_nav();
            let to = match ctx.space(space_id) {
                Some(space) => super::space::space_route(&space),
                None => Route::BoardPage { id },
            };
            navigator().push(to);
        });
    };
    let on_restore = move |_| {
        menu.run_as("put it back", api::slides::restore_presentation(id, presentation_id), move |()| {
            ctx.refresh_nav();
            reload += 1;
        });
    };
    let mut copied = use_signal(|| false);
    let on_copy = move |_| {
        spawn(async move {
            if copy_link(&Route::PresentationPage { id, presentation: presentation_id }).await {
                copied.set(true);
            } else {
                menu.fail("Couldn't copy the link; copy it from the address bar instead");
            }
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
                Dropdown {
                    id: format!("presentation-{presentation_id}"),
                    class: "page-action",
                    label: if copied() { "Link copied".to_owned() } else { format!("Rename, duplicate and more: {title}") },
                    align_end: true,
                    trigger: rsx! { Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 } },
                    if can_edit {
                        DropdownAction { onclick: move |_| renaming.set(true),
                            Icon { paths: icon::PENCIL, size: 16 }
                            span { class: "dropdown-item-text", "Rename" }
                        }
                        DropdownAction { onclick: on_duplicate,
                            Icon { paths: icon::COPY, size: 16 }
                            span { class: "dropdown-item-text", "Duplicate" }
                        }
                    }
                    DropdownAction { onclick: on_copy,
                        Icon { paths: icon::LINK, size: 16 }
                        span { class: "dropdown-item-text", "Copy link" }
                    }
                    if can_delete && !trashed {
                        DropdownSeparator {}
                        DropdownAction { danger: true, onclick: on_trash,
                            Icon { paths: icon::TRASH, size: 16 }
                            span { class: "dropdown-item-text", "Move to trash" }
                        }
                    }
                }
            },
            SpaceCrumb { space: space_id }
            span { class: "wk-crumb-sep", "/" }
            if renaming() {
                TitleField {
                    title: title.clone(),
                    on_done: move |next: Option<String>| {
                        renaming.set(false);
                        let Some(next) = next else { return };
                        let before = title_now.peek().clone();
                        title_now.set(Some(next.clone()));
                        spawn(async move {
                            if let Err(err) = api::slides::rename_presentation(id, presentation_id, next).await {
                                title_now.set(before);
                                menu.fail(format!("Couldn't rename it: {}", error_text(&err)));
                            }
                        });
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
        // Keyed by version too when it's reloaded, so the editor starts
        // over from what was loaded.
        {keyed(rsx! { SlidesEditor { key: "{presentation_id}-{reload}", board: id, presentation: found, can_edit, status_out: status } })}
    }
}

/// A box to type a presentation's new title in: Enter or clicking away
/// saves (`Some`), Esc doesn't (`None`).
#[component]
fn TitleField(title: String, on_done: EventHandler<Option<String>>) -> Element {
    let mut draft = use_signal(|| title.clone());
    let mut finished = use_signal(|| false);
    let original = use_signal(|| title.clone());
    let mut finish = move |save: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let next = draft.peek().trim().to_owned();
        if save && next != *original.peek() && validate_title(&next).is_ok() {
            on_done.call(Some(next));
        } else {
            on_done.call(None);
        }
    };
    rsx! {
        input {
            class: "sl-title-input",
            "aria-label": "Presentation title",
            maxlength: MAX_TITLE as i64,
            value: "{draft}",
            oninput: move |event| draft.set(event.value()),
            onkeydown: move |event| match event.key() {
                Key::Enter => finish(true),
                Key::Escape => finish(false),
                _ => {}
            },
            onblur: move |_| finish(true),
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
            },
        }
    }
}
