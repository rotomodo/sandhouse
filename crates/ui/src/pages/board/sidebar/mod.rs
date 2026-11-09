//! The side panel down the left of a board: its links, channels and
//! spaces, the Trash, the voice channel you're in and, on phones, the
//! board switcher.

use dioxus::prelude::*;
use uuid::Uuid;

mod channels;
mod resize;
mod spaces;
mod tree;

use channels::{ChannelSection, ChatSection};
use resize::{SideResizer, use_side_width};
use spaces::SpacesSection;

use super::{
    ctx::{Drag, DropTarget, use_board},
    dnd::{DropArea, Takes},
    notify_menu::BoardNotifyMenu,
    page_actions, space_dialog,
};
use models::{board::Permission, channel::ChannelKind};
use crate::{
    Route,
    components::{
        BoardTile, ErrorLine, NewBoardLink,
        icon::{self, Icon},
    },
    shell::use_my_boards,
    swipes::use_phone_nav,
    voice::{CallStatus, use_voice},
};

#[component]
pub(super) fn BoardSidebar() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let (id, name, look, meetings) = {
        let board = ctx.board.read();
        (board.id, board.name.clone(), board.look.clone(), board.show_meetings)
    };
    let width = use_side_width();

    rsx! {
        aside { class: "bw-side", "aria-label": "{name}", style: "--bw-side-w: {width}px",
            SideResizer { width }
            div { class: "bw-side-head",
                BoardTile { id, name: name.clone(), size: 28, image: look.image_url.clone(), color: look.color }
                BoardSwitcher { id, name: name.clone() }
                BoardNotifyMenu {}
            }
            div { class: "bw-side-scroll",
                nav { class: "bw-nav",
                    SideLink { to: Route::BoardPage { id }, icon: icon::HOME, label: "Overview",
                        active: matches!(route, Route::BoardPage { .. }),
                    }
                    // Only once the board's settings turn meetings on.
                    if meetings {
                        SideLink { to: Route::MeetingsPage { id }, icon: icon::CALENDAR, label: "Meetings",
                            active: matches!(route, Route::MeetingsPage { .. }),
                        }
                    }
                    if ctx.access().sees_settings() {
                        SideLink { to: Route::BoardSettingsPage { id, tab: String::new() }, icon: icon::GEAR, label: "Settings",
                            active: matches!(route, Route::BoardSettingsPage { .. }),
                        }
                    }
                }
                ChannelSection { kind: ChannelKind::Text }
                ChatSection {}
                ChannelSection { kind: ChannelKind::Voice }
                SpacesSection {}
            }
            if ctx.can(Permission::Delete) {
                TrashLink {}
            } else {
                div { class: "bw-side-foot",
                    SideLink { to: Route::Trash { id }, icon: icon::TRASH, label: "Trash",
                        active: matches!(route, Route::Trash { .. }),
                    }
                }
            }
            VoiceBar {}
        }
    }
}

#[component]
fn SideLink(to: Route, icon: &'static [&'static str], label: &'static str, active: bool) -> Element {
    rsx! {
        Link {
            class: if active { "bw-link bw-link-on" } else { "bw-link" },
            to,
            "aria-current": if active { "page" },
            Icon { paths: icon, size: 16 }
            span { class: "bw-link-label", "{label}" }
        }
    }
}

/// The trash, along the bottom of the side panel: where pages and work
/// items are dragged to throw them out, and what opens what's in there.
#[component]
fn TrashLink() -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let mut error = use_signal(|| None::<String>);
    let mut trashed = ctx.trashed;
    let lit = *ctx.target.read() == Some(DropTarget::Trash);
    let open = match route {
        Route::PageView { page, .. } | Route::WikiReader { page, .. } => Some(page),
        _ => None,
    };

    let here = route.clone();
    let drop = move |event: DragEvent| {
        event.prevent_default();
        event.stop_propagation();
        let dragged = *ctx.drag.peek();
        ctx.end_drag();
        match dragged {
            Some(Drag::Page(id)) => {
                error.set(None);
                spawn(async move {
                    match page_actions::trash(ctx, id, open).await {
                        Ok(()) => *trashed.write() += 1,
                        Err(err) => error.set(Some(format!("Couldn't move it to the trash: {err}"))),
                    }
                });
            }
            Some(Drag::Space(id)) => {
                error.set(None);
                let here = here.clone();
                spawn(async move {
                    match space_dialog::trash(ctx, id, here).await {
                        Ok(()) => *trashed.write() += 1,
                        Err(err) => error.set(Some(format!("Couldn't move it to the trash: {err}"))),
                    }
                });
            }
            // Its own errors show over the list it was dragged from.
            Some(Drag::Item { number, view }) => view.trash(number),
            None => {}
        }
    };

    let class = if lit { "bw-side-foot bw-side-foot-over" } else { "bw-side-foot" };

    rsx! {
        DropArea {
            class,
            target: DropTarget::Trash,
            takes: Takes::Dragged,
            ondrop: drop,
            SideLink { to: Route::Trash { id: ctx.id() }, icon: icon::TRASH, label: "Trash",
                active: matches!(route, Route::Trash { .. }),
            }
            ErrorLine { error: error(), class: "bw-add-error" }
        }
    }
}

/// The voice channel you're in, with Mute and Leave, along the bottom of the
/// side panel as in Discord. On every board's panel, since you stay in as
/// you move around.
#[component]
fn VoiceBar() -> Element {
    let voice = use_voice();
    let Some(conn) = voice.current.read().clone() else {
        return rsx! {};
    };
    let (mute_label, mute_icon) = match conn.muted {
        true => ("Unmute", icon::MIC_OFF),
        false => ("Mute", icon::MIC),
    };
    let (status, status_class) = match voice.call.read().status {
        CallStatus::Live => ("Voice connected", "bw-voicebar-status"),
        CallStatus::Connecting => ("Connecting…", "bw-voicebar-status bw-voicebar-status-wait"),
        CallStatus::Reconnecting => ("Reconnecting…", "bw-voicebar-status bw-voicebar-status-wait"),
        CallStatus::Lost => ("Voice connection lost", "bw-voicebar-status bw-voicebar-status-lost"),
    };

    rsx! {
        div { class: "bw-voicebar", role: "status",
            div { class: "bw-voicebar-text",
                span { class: status_class, "{status}" }
                Link { class: "bw-voicebar-where", to: Route::VoiceChannel { id: conn.board_id, channel: conn.channel_id },
                    "{conn.channel_name} / {conn.board_name}"
                }
            }
            button {
                class: if conn.muted { "bw-voicebar-button bw-voicebar-button-on" } else { "bw-voicebar-button" },
                r#type: "button",
                title: mute_label,
                "aria-label": mute_label,
                "aria-pressed": conn.muted,
                onclick: move |_| voice.toggle_mute(),
                Icon { paths: mute_icon, size: 18 }
            }
            button { class: "bw-voicebar-button bw-voicebar-leave", r#type: "button", title: "Leave", "aria-label": "Leave the voice channel",
                onclick: move |_| voice.leave(),
                Icon { paths: icon::HANG_UP, size: 18 }
            }
        }
    }
}

/// The board's name, which opens a menu of your boards: a `details`, so it
/// works before the wasm has loaded. The way between boards: another
/// board opens where you were last in it (as the Boards button does),
/// with its nav showing on phones, as this one's is.
#[component]
fn BoardSwitcher(id: Uuid, name: String) -> Element {
    let my_boards = use_my_boards();
    let boards = my_boards.boards.read().as_ref().map(|mine| mine.boards.clone()).unwrap_or_default();
    let nav = use_phone_nav();
    let here = use_route::<Route>();

    rsx! {
        details { class: "board-switch",
            summary { "aria-label": "{name}: switch board",
                span { class: "board-switch-current", "{name}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 16 }
            }
            div { class: "board-switch-menu",
                p { class: "board-switch-label", "Your boards" }
                for (board, other) in boards.into_iter().map(|board| { let other = board.id != id; (board, other) }) {
                    Link {
                        key: "{board.id}",
                        class: if board.id == id { "board-switch-item board-switch-item-on" } else { "board-switch-item" },
                        // This board's own: where you are, so it only
                        // closes the menu.
                        to: if other { my_boards.place(board.id).unwrap_or(Route::BoardPage { id: board.id }) } else { here.clone() },
                        onclick: move |_| {
                            if other {
                                nav.open_on_arrival();
                            }
                            // The menu, which stays open otherwise: the
                            // nav, and so this, stays on screen.
                            document::eval("document.querySelector('.board-switch[open]')?.removeAttribute('open');");
                        },
                        BoardTile { id: board.id, name: board.name.clone(), size: 24, image: board.image_url.clone(), color: board.color }
                        span { class: "board-switch-name", "{board.name}" }
                        if board.pending_count > 0 {
                            span { class: "dm-count", "{board.pending_count}" }
                        }
                    }
                }
                div { class: "board-switch-sep" }
                Link { class: "board-switch-item", to: Route::Boards {},
                    Icon { paths: icon::GRID, size: 18 }
                    span { class: "board-switch-name", "All boards" }
                }
                NewBoardLink { class: "board-switch-item",
                    Icon { paths: icon::PLUS, size: 18 }
                    span { class: "board-switch-name", "Start a board" }
                }
            }
        }
    }
}
