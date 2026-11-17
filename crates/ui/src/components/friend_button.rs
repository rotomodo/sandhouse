use dioxus::prelude::*;
use uuid::Uuid;

use models::friend::Friendship;
use crate::{
    Route,
    components::{ErrorLine, use_mutation},
};

/// On someone's profile: Add friend, Cancel request, Accept / Decline, or a
/// "Friends" tag. Unfriending is on the friends page, out of the way of
/// accidental clicks. Signed out, it links to sign in.
#[component]
pub fn FriendButton(
    user_id: Uuid,
    signed_in: bool,
    /// Where you stand, loaded with the profile (`api::friends::friendship`).
    status: Option<Friendship>,
) -> Element {
    // What the last click left it at; until then, what was loaded.
    let mut changed = use_signal(|| None::<Friendship>);
    let action = use_mutation();

    if !signed_in {
        return rsx! {
            Link { class: "button button-ghost button-small", to: Route::sign_in(), "Add friend" }
        };
    }
    let Some(status) = changed().or(status) else {
        return rsx! {};
    };

    let act = move |to: FriendAction| action.run(to.send(user_id), move |status| changed.set(Some(status)));
    let busy = action.busy();

    rsx! {
        match status {
            Friendship::None => rsx! {
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(FriendAction::Add), "Add friend"
                }
            },
            Friendship::Requested => rsx! {
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    title: "You asked to be friends. Click to take it back.",
                    onclick: move |_| act(FriendAction::Remove), "Cancel friend request"
                }
            },
            Friendship::Incoming => rsx! {
                button { class: "button button-primary button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(FriendAction::Accept), "Accept friend request"
                }
                button { class: "button button-ghost button-small", r#type: "button", disabled: busy,
                    onclick: move |_| act(FriendAction::Remove), "Decline"
                }
            },
            Friendship::Friends => rsx! {
                span { class: "friend-tag", "✓ Friends" }
            },
        }
        ErrorLine { error: action.error(), class: "form-error friend-error", inline: true }
    }
}

/// What a friend button or menu item asks the server for.
#[derive(Clone, Copy)]
pub(crate) enum FriendAction {
    Add,
    Accept,
    Remove,
}

impl FriendAction {
    /// The one step forward from `status`, and what its button says:
    /// asking, accepting, or taking a request back. `None` once you're
    /// friends (unfriending is on the friends page).
    pub(crate) fn next(status: Friendship) -> Option<(Self, &'static str)> {
        match status {
            Friendship::None => Some((Self::Add, "Add friend")),
            Friendship::Incoming => Some((Self::Accept, "Accept friend request")),
            Friendship::Requested => Some((Self::Remove, "Cancel friend request")),
            Friendship::Friends => None,
        }
    }

    /// Asks for it, with `user`; the answer is where you stand now.
    pub(crate) async fn send(self, user: Uuid) -> Result<Friendship, HttpError> {
        match self {
            Self::Add => api::friends::add_friend(user).await,
            Self::Accept => api::friends::accept_friend(user).await,
            Self::Remove => api::friends::remove_friend(user).await,
        }
    }
}
