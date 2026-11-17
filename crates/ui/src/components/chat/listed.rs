//! Messages listed in a dialog apart from the chat: its pinned ones
//! (`pins`) and what a search found (`search`). Each in full, with who
//! wrote it and when, over a foot the list fills in, and a way to it in
//! the chat (`JumpButton`).

use chrono::FixedOffset;
use dioxus::prelude::*;

use super::{
    message::{AppBadge, MessageFiles, body_html},
    use_chat,
};
use crate::{
    Route,
    components::{Avatar, markdown::Mentionable, popover},
    shell::use_me,
};
use models::channel::ChannelMessage;

/// One message in the list of the dialog `dialog`, which a click on its
/// author's name closes.
#[component]
pub(super) fn ListedMessage(
    message: ChannelMessage,
    offset: FixedOffset,
    dialog: &'static str,
    foot: Element,
) -> Element {
    let chat = use_chat();
    let me = use_me();
    let names = chat.usernames();
    let my_name = me.as_ref().and_then(|me| me.username.clone());
    let people = Mentionable { names: &names, me: my_name.as_deref() };
    rsx! {
        li { class: "ch-listed-item",
            div { class: "ch-listed-head",
                Avatar { user_id: message.author.id, url: message.author.avatar_url.clone(), size: 24 }
                if message.from_app {
                    // An app (a webhook) has no profile to go to.
                    span { class: "ch-msg-name ch-msg-app", "{message.author.display_name()}" }
                    AppBadge {}
                } else {
                    Link {
                        class: "ch-msg-name",
                        to: Route::Profile { handle: message.author.handle() },
                        onclick: move |_| popover::hide(dialog),
                        "{message.author.display_name()}"
                    }
                }
                span { class: "ch-msg-time", {message.created_at.with_timezone(&offset).format("%b %-d, %H:%M").to_string()} }
            }
            if !message.body.is_empty() {
                div { class: "ch-msg-body markdown", dangerous_inner_html: body_html(&message.body, None, people) }
            }
            MessageFiles { files: message.files.clone() }
            div { class: "ch-listed-foot", {foot} }
        }
    }
}

/// Closes `dialog` and goes to `message`: its thread, for a reply.
#[component]
pub(super) fn JumpButton(
    message: ChannelMessage,
    dialog: &'static str,
    onjump: EventHandler<ChannelMessage>,
) -> Element {
    let label = if message.thread_id.is_some() { "Open thread" } else { "Go to message" };
    rsx! {
        button {
            class: "button button-ghost button-small",
            r#type: "button",
            onclick: move |_| {
                popover::hide(dialog);
                onjump.call(message.clone());
            },
            "{label}"
        }
    }
}
