//! `/messages/new/<handle>`: a first message to someone, where their
//! profile's Message button goes. If the two already have a conversation,
//! it goes there instead.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    thread::{Composer, ThreadHead},
    use_inbox,
};
use crate::{
    api,
    models::{conversation::Message, friend::Friendship, user::PublicUser},
    ui::{Route, error_text},
};

#[component]
pub fn NewMessage(handle: String) -> Element {
    let loaded = use_server_future(use_reactive!(|handle| async move {
        let Some(profile) = api::profiles::profile(handle).await.map_err(|err| error_text(&err))? else {
            return Ok(None);
        };
        let user = profile.user;
        let existing = api::conversations::conversation_with(user.id).await.map_err(|err| error_text(&err))?;
        let friendship = api::friends::friendship(user.id).await.map_err(|err| error_text(&err))?;
        Ok::<_, String>(Some((user, existing, friendship.unwrap_or_default())))
    }))?;
    let inbox = use_inbox();

    match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { div { class: "dm-placeholder", p { "Couldn't load this person: {err}" } } },
        Some(Ok(None)) => rsx! { div { class: "dm-placeholder", p { "Nobody here goes by that name." } } },
        Some(Ok(Some((user, _, _)))) if user.id == inbox.me => rsx! {
            div { class: "dm-placeholder", p { "That's you." } }
        },
        Some(Ok(Some((_, Some(existing), _)))) => rsx! { OpenExisting { id: *existing } },
        Some(Ok(Some((user, None, friendship)))) => rsx! {
            FirstMessage { key: "{user.id}", to: user.clone(), friendship: *friendship }
        },
    }
}

/// Swaps in the conversation the two already have.
#[component]
fn OpenExisting(id: Uuid) -> Element {
    use_effect(move || {
        navigator().replace(Route::Thread { id });
    });
    rsx! { p { class: "feed-note", "Opening your conversation…" } }
}

#[component]
fn FirstMessage(to: PublicUser, friendship: Friendship) -> Element {
    let inbox = use_inbox();
    let draft = use_signal(String::new);
    let mut sending = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let name = to.display_name().to_owned();
    let friends = friendship == Friendship::Friends;
    let to_id = to.id;

    let send = move |_| {
        let body = draft.read().trim().to_owned();
        if body.is_empty() || sending() {
            return;
        }
        if let Err(err) = Message::validate_body(&body) {
            error.set(Some(err));
            return;
        }
        sending.set(true);
        spawn(async move {
            match api::conversations::start_conversation(to_id, body).await {
                Ok(id) => {
                    inbox.refresh();
                    navigator().replace(Route::Thread { id });
                }
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    sending.set(false);
                }
            }
        });
    };

    rsx! {
        document::Title { "Message {name} · SandHouse" }
        ThreadHead { with: to.clone(), friends, back: Route::Inbox {} }
        div { class: "dm-messages",
            div { class: "dm-thread-empty",
                if friends {
                    p { "Start a conversation with {name}." }
                } else {
                    p { "You and {name} aren't friends, so this goes to their message requests." }
                    p { "You can send one message until they accept it, so make it count: say who you are and why you're writing." }
                }
            }
        }
        if let Some(err) = error() {
            p { class: "form-error dm-error", role: "alert", "{err}" }
        }
        Composer {
            draft,
            disabled: false,
            sending: sending(),
            placeholder: format!("Message {name}"),
            onsend: send,
        }
    }
}
