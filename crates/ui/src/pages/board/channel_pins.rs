//! A text channel's pinned messages, from the pin in its header: the last
//! pinned first, each in full, with who pinned it, a way to it in the
//! channel (or its thread), and a way to unpin it. Fetched each time it's
//! opened. Pinning is on each message's bar (`MessageList::pin`).

use chrono::FixedOffset;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    channel::{MessageFiles, body_html},
    channel_dialog::member_name,
    use_board,
};
use crate::{
    Route,
    components::{
        Avatar, ErrorLine, LoadError, Loading, PopoverDialog, capitalized,
        icon::{self, Icon},
        markdown::Mentionable,
        popover,
    },
    error_text, keyed,
    shell::use_me,
};
use models::channel::ChannelMessage;

/// The dialog's id.
const PINS: &str = "ch-pins";

/// The header's pin, which opens the list (`opened` counts how often, so
/// each time fetches afresh).
#[component]
pub(super) fn PinsButton(opened: Signal<u64>) -> Element {
    let mut opened = opened;
    rsx! {
        button {
            class: "ch-pins-button",
            r#type: "button",
            title: "Pinned messages",
            "aria-label": "Pinned messages",
            "popovertarget": PINS,
            onclick: move |_| opened += 1,
            Icon { paths: icon::PIN, size: 16 }
        }
    }
}

/// The list, for the channel `channel` on `board`. `onjump` hears the
/// message to go to.
#[component]
pub(super) fn PinsDialog(
    board: Uuid,
    channel: Uuid,
    opened: Signal<u64>,
    offset: FixedOffset,
    onjump: EventHandler<ChannelMessage>,
) -> Element {
    let count = opened();
    rsx! {
        PopoverDialog { id: PINS, class: "space-dialog ch-pins-dialog", title: "Pinned messages",
            if count > 0 {
                {keyed(rsx! { PinsList { key: "{count}", board, channel, offset, onjump } })}
            }
        }
    }
}

#[component]
fn PinsList(board: Uuid, channel: Uuid, offset: FixedOffset, onjump: EventHandler<ChannelMessage>) -> Element {
    let ctx = use_board();
    let me = use_me();
    let mut pins = use_signal(|| None::<Result<Vec<ChannelMessage>, String>>);
    let mut error = use_signal(|| None::<String>);
    use_future(move || async move {
        let fetched = api::channels::list_pinned_messages(board, channel).await.map_err(|err| error_text(&err));
        pins.set(Some(fetched));
    });
    let unpin = move |message: Uuid| {
        spawn(async move {
            match api::channels::pin_channel_message(board, channel, message, false).await {
                Ok(()) => {
                    if let Some(Ok(list)) = pins.write().as_mut() {
                        list.retain(|pin| pin.id != message);
                    }
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
        });
    };

    let names: Vec<String> = ctx.board.read().members.iter().filter_map(|member| member.username.clone()).collect();
    let my_name = me.as_ref().and_then(|me| me.username.clone());
    let my_id = me.as_ref().map(|me| me.id);
    let people = Mentionable { names: &names, me: my_name.as_deref() };

    let shown = match pins() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load the pinned messages", err } },
        Some(Ok(list)) => list,
    };
    if shown.is_empty() {
        return rsx! {
            p { class: "ch-pins-empty", "Nothing's pinned yet. Pin a message from its bar to keep it here, for everyone in the channel." }
        };
    }
    rsx! {
        ErrorLine { error: error() }
        ul { class: "ch-pins",
            for pin in shown {
                li { key: "{pin.id}", class: "ch-pin",
                    div { class: "ch-pin-head",
                        Avatar { user_id: pin.author.id, url: pin.author.avatar_url.clone(), size: 24 }
                        Link {
                            class: "ch-msg-name",
                            to: Route::Profile { handle: pin.author.handle() },
                            onclick: move |_| popover::hide(PINS),
                            "{pin.author.display_name()}"
                        }
                        span { class: "ch-msg-time", {pin.created_at.with_timezone(&offset).format("%b %-d, %H:%M").to_string()} }
                    }
                    if !pin.body.is_empty() {
                        div { class: "ch-msg-body markdown", dangerous_inner_html: body_html(&pin.body, None, people) }
                    }
                    MessageFiles { files: pin.files.clone() }
                    div { class: "ch-pin-foot",
                        span { class: "ch-pin-by",
                            match pin.pinned_by {
                                Some(by) if Some(by) == my_id => "Pinned by you".to_owned(),
                                Some(by) => format!("Pinned by {}", member_name(ctx, by).unwrap_or_else(|| "someone".into())),
                                None => "Pinned".to_owned(),
                            }
                        }
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: {
                                let pin = pin.clone();
                                move |_| {
                                    popover::hide(PINS);
                                    onjump.call(pin.clone());
                                }
                            },
                            if pin.thread_id.is_some() { "Open thread" } else { "Go to message" }
                        }
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: move |_| unpin(pin.id),
                            "Unpin"
                        }
                    }
                }
            }
        }
    }
}
