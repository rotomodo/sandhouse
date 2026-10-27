use dioxus::prelude::*;
use uuid::Uuid;

use super::{ConfirmAction, ErrorLine, use_mutation};
use crate::api;

/// On someone's profile: Block (with a confirm step saying what it does), or
/// Unblock once blocked. The page owns `blocked`; `on_change` gets the new
/// value after the server agrees.
#[component]
pub fn BlockButton(user_id: Uuid, name: String, blocked: bool, on_change: EventHandler<bool>) -> Element {
    let mut confirming = use_signal(|| false);
    let action = use_mutation();

    let set_blocked = move |block: bool| {
        let call = async move {
            if block {
                api::safety::block_user(user_id).await
            } else {
                api::safety::unblock_user(user_id).await
            }
        };
        action.run(call, move |()| on_change.call(block));
    };

    rsx! {
        if blocked {
            button { class: "button button-ghost button-small", r#type: "button", disabled: action.busy(),
                onclick: move |_| set_blocked(false), "Unblock"
            }
        } else if confirming() {
            div { class: "block-confirm", role: "group", "aria-label": "Confirm block",
                p { "Block {name}? You won't see each other's posts, and neither of you can message, friend or comment on the other. They won't be told." }
                div { class: "report-actions",
                    ConfirmAction { mutation: action, open: confirming, label: "Block", on_confirm: move |_| set_blocked(true) }
                }
            }
        } else {
            button { class: "button button-ghost button-small", r#type: "button",
                onclick: move |_| confirming.set(true), "Block"
            }
        }
        ErrorLine { error: action.error(), inline: true }
    }
}
