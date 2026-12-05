//! Searching a chat, from the magnifier in its header: its messages that
//! match, thread replies too, newest first (`api::chats::search_chat`),
//! each with a way to it in the chat or its thread. The same for a board's
//! channels and direct chats.

use chrono::FixedOffset;
use dioxus::prelude::*;

use super::{
    listed::{JumpButton, ListedMessage},
    use_chat,
};
use crate::components::{ErrorLine, IconButton, PopoverDialog, icon, use_mutation};
use models::channel::{ChannelMessage, ChatSearch};

/// The dialog's id.
const SEARCH: &str = "ch-search";

/// The header's magnifier, which opens the search. Inside the chat's page,
/// under its `ChatCtx`.
#[component]
pub(crate) fn SearchButton() -> Element {
    rsx! {
        IconButton { class: "ch-head-button", label: "Search messages", icon: icon::SEARCH, "popovertarget": SEARCH }
    }
}

/// The search, for the chat. It keeps its last search and what it found
/// while closed. `onjump` hears the message to go to.
#[component]
pub(super) fn SearchDialog(offset: FixedOffset, onjump: EventHandler<ChannelMessage>) -> Element {
    let channel = use_chat().channel;
    let mut text = use_signal(String::new);
    // What the last search found, and what it was for.
    let mut found = use_signal(|| None::<(String, Vec<ChannelMessage>)>);
    let searching = use_mutation();
    let search = move |evt: FormEvent| {
        evt.prevent_default();
        let wanted = match ChatSearch::text(&text.peek()) {
            Ok(wanted) => wanted,
            Err(_) => return,
        };
        let call = api::chats::search_chat(channel, wanted.clone());
        searching.run(call, move |messages| found.set(Some((wanted, messages))));
    };

    rsx! {
        PopoverDialog { id: SEARCH, class: "space-dialog ch-list-dialog", title: "Search messages",
            form { class: "ch-search", role: "search", onsubmit: search,
                input {
                    class: "input",
                    r#type: "search",
                    "aria-label": "Search messages",
                    placeholder: "Words, a name, a link…",
                    maxlength: ChatSearch::MAX_TEXT as i64,
                    autofocus: true,
                    value: "{text}",
                    oninput: move |evt| text.set(evt.value()),
                }
                button { class: "button", r#type: "submit", disabled: searching.busy(),
                    if searching.busy() { "Searching…" } else { "Search" }
                }
            }
            ErrorLine { error: searching.error() }
            if let Some((wanted, messages)) = found() {
                if messages.is_empty() {
                    p { class: "ch-listed-empty", "No messages match “{wanted}”." }
                } else {
                    if messages.len() as i64 == ChatSearch::LIMIT {
                        p { class: "ch-listed-empty", "The newest {ChatSearch::LIMIT} matches." }
                    }
                    ul { class: "ch-listed",
                        for message in messages {
                            ListedMessage {
                                key: "{message.id}",
                                message: message.clone(),
                                offset,
                                dialog: SEARCH,
                                foot: rsx! {
                                    span { class: "ch-listed-note",
                                        if message.thread_id.is_some() { "In a thread" }
                                    }
                                    JumpButton { message, dialog: SEARCH, onjump }
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}
