//! `/u/<handle>`: someone's public profile and their posts. The handle is
//! their username, or their id if they haven't picked one (see
//! `PublicUser::handle`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::user::Profile as ProfileData,
    ui::{
        Route,
        components::{Avatar, Footer, FriendButton, PostCard, ProfileCard, ProfileLinks, TopBar, joined},
        error_text,
        pages::FeedQuery,
    },
};

#[component]
pub fn Profile(handle: String) -> Element {
    // Rendered on the server like the feed, so a shared profile link
    // arrives filled in.
    let profile = use_server_future(use_reactive!(|handle| async move {
        api::profiles::profile(handle).await.map_err(|err| error_text(&err))
    }))?;
    let me = use_server_future(api::current_user)?;
    let my_id = match &*me.read() {
        Some(Ok(Some(user))) => Some(user.id),
        _ => None,
    };

    let body = match &*profile.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load this profile: {err}" } },
        Some(Ok(None)) => rsx! {
            document::Title { "No such person · SandHouse" }
            div { class: "feed-empty",
                p { "Nobody here goes by that name." }
                Link { to: Route::Feed { query: FeedQuery::default() }, "Back to the feed" }
            }
        },
        Some(Ok(Some(profile))) => rsx! {
            PublicProfile { profile: profile.clone(), mine: my_id == Some(profile.user.id), signed_in: my_id.is_some() }
        },
    };

    rsx! {
        TopBar { query: FeedQuery::default() }
        main { class: "profile-page", {body} }
        Footer {}
    }
}

#[component]
fn PublicProfile(profile: ProfileData, mine: bool, signed_in: bool) -> Element {
    let name = profile.user.display_name().to_owned();

    rsx! {
        document::Title { "{name} · SandHouse" }
        ProfileCard {
            avatar: rsx! {
                Avatar { user_id: profile.user.id, url: profile.user.avatar_url.clone(), size: 96 }
            },
            name: rsx! { h1 { "{name}" } },
            meta: rsx! { span { "{joined(profile.joined_at)}" } },
            bio: rsx! {
                match &profile.bio {
                    Some(bio) => rsx! { p { "{bio}" } },
                    None => rsx! { p { class: "profile-bio-empty", "No bio yet." } },
                }
            },
            links: rsx! { ProfileLinks { links: profile.social_links.clone() } },
            actions: rsx! {
                if mine {
                    Link { class: "button button-ghost button-small", to: Route::Account { notice: String::new() }, "Edit profile" }
                } else {
                    if signed_in {
                        Link { class: "button button-primary button-small", to: Route::NewMessage { handle: profile.user.handle() }, "Message" }
                    } else {
                        Link { class: "button button-primary button-small", to: Route::SignIn { error: String::new() }, "Message" }
                    }
                    FriendButton { user_id: profile.user.id, signed_in }
                    // Where inviting will go; shown now so the page has its
                    // final shape.
                    button { class: "button button-ghost button-small", r#type: "button", disabled: true,
                        "Invite to a board"
                        span { class: "soon", "Soon" }
                    }
                }
            },
        }
        section { class: "profile-posts", "aria-labelledby": "profile-posts-heading",
            h2 { id: "profile-posts-heading", if mine { "Your posts" } else { "Posts" } }
            ProfilePosts { author: profile.user.id }
        }
    }
}

#[component]
fn ProfilePosts(author: Uuid) -> Element {
    let posts = use_server_future(use_reactive!(|author| async move {
        api::posts::list_posts(None, None, Some(author), None).await.map_err(|err| error_text(&err))
    }))?;

    match &*posts.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't load posts: {err}" } },
        Some(Ok(posts)) if posts.is_empty() => rsx! { p { class: "profile-posts-empty", "Nothing posted yet." } },
        Some(Ok(posts)) => rsx! {
            div { class: "posts",
                for post in posts {
                    PostCard { key: "{post.id}", post: post.clone() }
                }
            }
        },
    }
}
