//! Friends, inside Messages (there's no friends page): requests to you, to
//! accept or decline; your friends, each a tap from a conversation; and the
//! requests you sent, to take back. People are added from their profile
//! (`FriendButton`) or Discover's People view.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::friend::{Friend, FriendLists},
    ui::{
        Route,
        components::{Avatar, ErrorLine, ago, use_mutation},
        error_text,
        panels::use_panels,
    },
};

#[component]
pub(crate) fn FriendsSection() -> Element {
    let mut lists = use_resource(|| async { api::friends::friends().await.map_err(|err| error_text(&err)) });
    let answer = use_mutation();
    let panels = use_panels();

    // Every answer refetches the lists, which keeps the three in step, and
    // the Messages dot, which counts friend requests.
    let act = move |user: Uuid, accept: bool| {
        let call = async move {
            if accept {
                api::friends::accept_friend(user).await
            } else {
                api::friends::remove_friend(user).await
            }
        };
        answer.run(call, move |_| {
            lists.restart();
            if let Some(panels) = panels {
                panels.refresh_counts();
            }
        });
    };

    let Some(Ok(FriendLists { friends, incoming, outgoing })) = lists.cloned() else {
        return rsx! {};
    };

    rsx! {
        section { class: "dm-friends", "aria-label": "Friends",
            ErrorLine { error: answer.error() }
            if !incoming.is_empty() {
                h2 { class: "dm-friends-head", "Friend requests" }
                ul { class: "dm-friend-requests",
                    for friend in incoming {
                        li { key: "{friend.user.id}", class: "dm-friend-request",
                            FriendWho { friend: friend.clone(), note: format!("asked {}", ago(friend.since)) }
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
            h2 { class: "dm-friends-head", "Friends" }
            if friends.is_empty() {
                p { class: "dm-friends-empty",
                    "No friends yet. Add people from their profile or Discover's People; friends' messages skip your requests."
                }
            } else {
                ul { class: "dm-friend-strip",
                    for friend in friends {
                        li { key: "{friend.user.id}",
                            Link {
                                class: "dm-friend",
                                to: Route::NewMessage { handle: friend.user.handle(), about: String::new() },
                                title: "Message {friend.user.display_name()}",
                                Avatar { user_id: friend.user.id, url: friend.user.avatar_url.clone(), size: 40 }
                                span { class: "dm-friend-name", "{friend.user.display_name()}" }
                            }
                        }
                    }
                }
            }
            if !outgoing.is_empty() {
                details { class: "dm-sent",
                    summary { "Requests you sent ({outgoing.len()})" }
                    ul { class: "dm-friend-requests",
                        for friend in outgoing {
                            li { key: "{friend.user.id}", class: "dm-friend-request",
                                FriendWho { friend: friend.clone(), note: format!("sent {}", ago(friend.since)) }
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
}

#[component]
fn FriendWho(friend: Friend, note: String) -> Element {
    let user = &friend.user;
    rsx! {
        Link { class: "dm-friend-who", to: Route::Profile { handle: user.handle() },
            Avatar { user_id: user.id, url: user.avatar_url.clone(), size: 32 }
            span { class: "dm-friend-text",
                span { class: "dm-friend-name", "{user.display_name()}" }
                span { class: "dm-friend-note", "{note}" }
            }
        }
    }
}
