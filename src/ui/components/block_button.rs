use dioxus::prelude::*;
use uuid::Uuid;

use crate::{api, ui::error_text};

/// On someone's profile: Block (with a confirm step saying what it does), or
/// Unblock once blocked. `on_change` gets whether they're blocked now.
#[component]
pub fn BlockButton(user_id: Uuid, name: String, on_change: EventHandler<bool>) -> Element {
    let loaded = use_server_future(use_reactive!(|user_id| async move {
        api::safety::has_blocked(user_id).await.unwrap_or(false)
    }))?;
    let mut changed = use_signal(|| None::<bool>);
    let mut confirming = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let Some(blocked) = changed().or_else(|| *loaded.read()) else {
        return rsx! {};
    };

    let mut set_blocked = move |block: bool| {
        busy.set(true);
        spawn(async move {
            let result = if block {
                api::safety::block_user(user_id).await
            } else {
                api::safety::unblock_user(user_id).await
            };
            match result {
                Ok(()) => {
                    changed.set(Some(block));
                    confirming.set(false);
                    error.set(None);
                    on_change.call(block);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            busy.set(false);
        });
    };

    rsx! {
        if blocked {
            button { class: "button button-ghost button-small", r#type: "button", disabled: busy(),
                onclick: move |_| set_blocked(false), "Unblock"
            }
        } else if confirming() {
            div { class: "block-confirm", role: "group", "aria-label": "Confirm block",
                p { "Block {name}? You won't see each other's posts, and neither of you can message, friend or comment on the other. They won't be told." }
                div { class: "report-actions",
                    button { class: "button button-danger button-small", r#type: "button", disabled: busy(),
                        onclick: move |_| set_blocked(true), "Block"
                    }
                    button { class: "button button-ghost button-small", r#type: "button",
                        onclick: move |_| confirming.set(false), "Cancel"
                    }
                }
            }
        } else {
            button { class: "button button-ghost button-small", r#type: "button",
                onclick: move |_| confirming.set(true), "Block"
            }
        }
        if let Some(err) = error() {
            span { class: "form-error", role: "alert", "{err}" }
        }
    }
}
