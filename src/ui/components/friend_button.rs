use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::friend::Friendship,
    ui::{
        Route,
        components::{ErrorLine, use_mutation},
    },
};

/// On someone's profile: Add friend, Cancel request, Accept / Decline, or a
/// "Friends" tag. Unfriending is on the friends page, out of the way of
/// accidental clicks. Signed out, it links to sign in.
#[component]
pub fn FriendButton(user_id: Uuid, signed_in: bool) -> Element {
    let loaded = use_server_future(use_reactive!(|user_id| async move {
        api::friends::friendship(user_id).await.ok().flatten()
    }))?;
    // What the last click left it at; until then, what was loaded.
    let mut changed = use_signal(|| None::<Friendship>);
    let action = use_mutation();

    if !signed_in {
        return rsx! {
            Link { class: "button button-ghost button-small", to: Route::sign_in(), "Add friend" }
        };
    }
    let Some(status) = changed().or_else(|| loaded.read().flatten()) else {
        return rsx! {};
    };

    let act = move |to: Action| {
        let call = async move {
            match to {
                Action::Add => api::friends::add_friend(user_id).await,
                Action::Accept => api::friends::accept_friend(user_id).await,
                Action::Remove => api::friends::remove_friend(user_id).await,
            }
        };
        action.run(call, move |status| changed.set(Some(status)));
    };
    let busy = action.busy();

    rsx! {
        match status {
            Friendship::None => rsx! {
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(Action::Add), "Add friend"
                }
            },
            Friendship::Requested => rsx! {
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    title: "You asked to be friends. Click to take it back.",
                    onclick: move |_| act(Action::Remove), "Cancel friend request"
                }
            },
            Friendship::Incoming => rsx! {
                button { class: "button button-primary button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(Action::Accept), "Accept friend request"
                }
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(Action::Remove), "Decline"
                }
            },
            Friendship::Friends => rsx! {
                span { class: "friend-tag", "✓ Friends" }
            },
        }
        ErrorLine { error: action.error(), class: "form-error friend-error", inline: true }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Add,
    Accept,
    Remove,
}
