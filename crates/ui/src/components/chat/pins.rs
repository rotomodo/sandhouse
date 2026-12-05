//! A chat's pinned messages, from the pin in its header: the last pinned
//! first, each in full, with who pinned it, a way to it in the chat (or
//! its thread), and a way to unpin it. Fetched each time it's
//! opened. Pinning is on each message's bar (`MessageList::pin`).

use chrono::FixedOffset;
use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    listed::{JumpButton, ListedMessage},
    use_chat,
};
use crate::{
    components::{ErrorLine, IconButton, LoadError, Loading, PopoverDialog, capitalized, icon},
    error_text, keyed,
    shell::use_me,
};
use models::channel::ChannelMessage;

/// The dialog's id.
const PINS: &str = "ch-pins";

/// The header's pin, which opens the chat's list (`ChatCtx::pins_opened`
/// counts how often, so each time fetches afresh). Inside the chat's page,
/// under its `ChatCtx`.
#[component]
pub(crate) fn PinsButton() -> Element {
    let mut opened = use_chat().pins_opened;
    rsx! {
        IconButton {
            class: "ch-head-button",
            label: "Pinned messages",
            icon: icon::PIN,
            "popovertarget": PINS,
            onclick: move |_| opened += 1,
        }
    }
}

/// The list, for the chat. `onjump` hears the message to go to.
#[component]
pub(super) fn PinsDialog(offset: FixedOffset, onjump: EventHandler<ChannelMessage>) -> Element {
    let chat = use_chat();
    let count = (chat.pins_opened)();
    rsx! {
        PopoverDialog { id: PINS, class: "space-dialog ch-list-dialog", title: "Pinned messages",
            if count > 0 {
                {keyed(rsx! { PinsList { key: "{count}", offset, onjump } })}
            }
        }
    }
}

#[component]
fn PinsList(offset: FixedOffset, onjump: EventHandler<ChannelMessage>) -> Element {
    let chat = use_chat();
    let channel = chat.channel;
    let me = use_me();
    let mut pins = use_signal(|| None::<Result<Vec<ChannelMessage>, String>>);
    let mut error = use_signal(|| None::<String>);
    use_future(move || async move {
        let fetched = api::chats::chat_pins(channel).await.map_err(|err| error_text(&err));
        pins.set(Some(fetched));
    });
    let unpin = move |message: Uuid| {
        spawn(async move {
            match api::chats::pin_chat_message(channel, message, false).await {
                Ok(()) => {
                    if let Some(Ok(list)) = pins.write().as_mut() {
                        list.retain(|pin| pin.id != message);
                    }
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
        });
    };

    let my_id = me.as_ref().map(|me| me.id);

    let shown = match pins() {
        None => return rsx! { Loading {} },
        Some(Err(err)) => return rsx! { LoadError { what: "load the pinned messages", err } },
        Some(Ok(list)) => list,
    };
    if shown.is_empty() {
        return rsx! {
            p { class: "ch-listed-empty", "Nothing's pinned yet." }
        };
    }
    rsx! {
        ErrorLine { error: error() }
        ul { class: "ch-listed",
            for pin in shown {
                ListedMessage {
                    key: "{pin.id}",
                    message: pin.clone(),
                    offset,
                    dialog: PINS,
                    foot: rsx! {
                        span { class: "ch-listed-note",
                            match pin.pinned_by {
                                Some(by) if Some(by) == my_id => "Pinned by you".to_owned(),
                                Some(by) => format!("Pinned by {}", chat.name_of(by).unwrap_or_else(|| "someone".into())),
                                None => "Pinned".to_owned(),
                            }
                        }
                        JumpButton { message: pin.clone(), dialog: PINS, onjump }
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: move |_| unpin(pin.id),
                            "Unpin"
                        }
                    },
                }
            }
        }
    }
}
