//! `/friends`: requests to you, your friends, and requests you sent. People
//! are added from their profile (`FriendButton`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::friend::{Friend, FriendLists},
    ui::{
        Route,
        components::{Avatar, Footer, TopBar, ago},
        error_text,
        pages::FeedQuery,
    },
};

#[component]
pub fn Friends() -> Element {
    let loaded = use_server_future(|| async {
        if api::current_user().await.map_err(|err| err.to_string())?.is_none() {
            return Ok(None);
        }
        api::friends::friends().await.map(Some).map_err(|err| error_text(&err))
    })?;

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Ok(Some(lists))) => rsx! { FriendsLists { initial: lists.clone() } },
        Some(Ok(None)) => rsx! {
            div { class: "card account-signed-out",
                p { "Sign in to see your friends." }
                Link { class: "button button-primary", to: Route::SignIn { error: String::new() }, "Sign in" }
            }
        },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load your friends: {err}" } },
    };

    rsx! {
        document::Title { "Friends · SandHouse" }
        TopBar { query: FeedQuery::default() }
        main { class: "friends-page",
            header { class: "friends-head",
                h1 { "Friends" }
                Link { class: "button button-ghost button-small", to: Route::Inbox {}, "Messages" }
            }
            {body}
        }
        Footer {}
    }
}

#[component]
fn FriendsLists(initial: FriendLists) -> Element {
    let mut lists = use_signal(|| initial);
    let mut error = use_signal(|| None::<String>);

    // Every action refetches the lists, which keeps the three in step.
    let act = move |user: Uuid, accept: bool| {
        spawn(async move {
            let result = if accept {
                api::friends::accept_friend(user).await
            } else {
                api::friends::remove_friend(user).await
            };
            if let Err(err) = result {
                error.set(Some(error_text(&err)));
                return;
            }
            match api::friends::friends().await {
                Ok(fresh) => {
                    lists.set(fresh);
                    error.set(None);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
        });
    };

    let FriendLists { friends, incoming, outgoing } = lists();

    rsx! {
        if let Some(err) = error() {
            p { class: "form-error", role: "alert", "{err}" }
        }
        if !incoming.is_empty() {
            section { class: "card friends-section",
                h2 { "Friend requests" }
                ul { class: "friends-list",
                    for friend in incoming {
                        FriendRow { key: "{friend.user.id}", friend: friend.clone(), note: format!("asked {}", ago(friend.since)),
                            button { class: "button button-primary button-small", r#type: "button",
                                onclick: move |_| act(friend.user.id, true), "Accept"
                            }
                            button { class: "button button-ghost button-small", r#type: "button",
                                onclick: move |_| act(friend.user.id, false), "Decline"
                            }
                        }
                    }
                }
            }
        }
        section { class: "card friends-section",
            h2 { "Your friends" }
            if friends.is_empty() {
                p { class: "friends-empty",
                    "No friends yet. Find people through their posts and add them from their profile; friends' messages skip your requests."
                }
            } else {
                ul { class: "friends-list",
                    for friend in friends {
                        FriendRow { key: "{friend.user.id}", friend: friend.clone(), note: String::new(),
                            Link { class: "button button-ghost button-small", to: Route::NewMessage { handle: friend.user.handle() }, "Message" }
                            button { class: "button button-ghost button-small", r#type: "button",
                                title: "Unfriend",
                                onclick: move |_| act(friend.user.id, false), "Remove"
                            }
                        }
                    }
                }
            }
        }
        if !outgoing.is_empty() {
            section { class: "card friends-section",
                h2 { "Sent requests" }
                ul { class: "friends-list",
                    for friend in outgoing {
                        FriendRow { key: "{friend.user.id}", friend: friend.clone(), note: format!("sent {}", ago(friend.since)),
                            button { class: "button button-ghost button-small", r#type: "button",
                                onclick: move |_| act(friend.user.id, false), "Cancel"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn FriendRow(friend: Friend, note: String, children: Element) -> Element {
    let user = &friend.user;
    rsx! {
        li { class: "friends-row",
            Link { class: "friends-who", to: Route::Profile { handle: user.handle() },
                Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 40 }
                span { class: "friends-name", "{user.display_name()}" }
                if !note.is_empty() {
                    span { class: "friends-note", "{note}" }
                }
            }
            div { class: "friends-actions", {children} }
        }
    }
}
