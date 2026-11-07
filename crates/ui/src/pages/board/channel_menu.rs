//! A channel's ⋯ menu, in its header and on its row in the side panel,
//! where right-clicking the row opens it too. What's in it depends on the
//! channel and your role: Edit members for a text channel (with the
//! permission adding channels takes), Add people and Rename for a chat, Leave for a
//! members-only channel or chat, and Delete channel (same permission). A
//! text channel or chat starts with how much of it reaches you
//! (`notify_menu::NotifyChoices`). On its row, Open in new tab comes
//! first. A voice channel with none of the rest for you has no menu
//! (`has_menu`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    BoardCtx,
    channel_dialog::{self, PeopleFor},
    notify_menu::NotifyChoices,
    use_board,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator,
        icon::{self, Icon},
    },
    error_text,
};
use models::{
    board::Permission,
    channel::{Channel, ChannelKind},
};

/// The menu's id, for `open_menu`: one per channel and `place`.
pub(super) fn menu_id(place: &str, channel: Uuid) -> String {
    format!("channel-menu-{place}-{channel}")
}

/// Whether there's anything in `channel`'s menu for you.
pub(super) fn has_menu(ctx: BoardCtx, channel: &Channel) -> bool {
    channel.kind == ChannelKind::Text || channel.is_chat || channel.members.is_some() || ctx.can(Permission::Channels)
}

#[component]
pub(super) fn ChannelMenu(
    channel: Channel,
    /// Where it is ("head", "side"), for its id.
    place: &'static str,
    /// Lines the menu up with the button's right edge.
    #[props(default)]
    align_end: bool,
    onerror: EventHandler<String>,
) -> Element {
    let ctx = use_board();
    let route = use_route::<Route>();
    let can_manage = ctx.can(Permission::Channels);
    let (board, id) = (ctx.id(), channel.id);
    let text = channel.kind == ChannelKind::Text;
    let can_leave = channel.is_chat || channel.members.is_some();
    let name = if channel.is_chat { "this chat".to_owned() } else { channel.name.clone() };
    let open_here = matches!(route,
        Route::TextChannel { channel, .. } | Route::ChannelThread { channel, .. } if channel == id);

    let leave = move |_| {
        spawn(async move {
            match api::channels::leave_channel(board, id).await {
                Ok(()) => {
                    ctx.fetch_nav().await;
                    if open_here {
                        navigator().push(Route::BoardPage { id: board });
                    }
                }
                Err(err) => onerror.call(format!("Couldn't leave: {}", error_text(&err))),
            }
        });
    };

    rsx! {
        Dropdown {
            id: menu_id(place, id),
            class: "page-action",
            label: format!("More: {name}"),
            align_end,
            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
            // Not in its own header, where it's open already.
            if place != "head" {
                DropdownNewTab { to: channel_dialog::channel_route(ctx, &channel) }
                DropdownSeparator {}
            }
            if text {
                NotifyChoices { channel: Some(id) }
                if channel.is_chat || can_manage || can_leave {
                    DropdownSeparator {}
                }
            }
            if channel.is_chat {
                DropdownAction {
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::AddToChat(channel.clone()))
                    },
                    Icon { paths: icon::PLUS, size: 16 }
                    span { class: "dropdown-item-text", "Add people…" }
                }
                DropdownAction {
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::Rename(channel.clone()))
                    },
                    Icon { paths: icon::PENCIL, size: 16 }
                    span { class: "dropdown-item-text", "Rename…" }
                }
            } else if text && can_manage {
                DropdownAction {
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::Members(channel.clone()))
                    },
                    Icon { paths: icon::PEOPLE, size: 16 }
                    span { class: "dropdown-item-text", "Edit members…" }
                }
            }
            if can_leave {
                DropdownAction { onclick: leave,
                    Icon { paths: icon::LOG_OUT, size: 16 }
                    span { class: "dropdown-item-text", if channel.is_chat { "Leave chat" } else { "Leave channel" } }
                }
            }
            if can_manage && !channel.is_chat {
                if text {
                    DropdownSeparator {}
                }
                DropdownAction {
                    danger: true,
                    onclick: {
                        let channel = channel.clone();
                        move |_| channel_dialog::open(ctx, PeopleFor::Delete(channel.clone()))
                    },
                    Icon { paths: icon::TRASH, size: 16 }
                    span { class: "dropdown-item-text", "Delete channel" }
                }
            }
        }
    }
}
