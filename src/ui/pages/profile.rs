//! `/u/<handle>`: someone's public profile and their posts. The handle is
//! their username, or their id if they haven't picked one (see
//! `PublicUser::handle`).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::{safety::ReportTarget, user::Profile as ProfileData, wiki},
    ui::{
        Route,
        components::{
            Avatar, BlockButton, DESCRIPTION_CHARS, Footer, FriendButton, Missing, PageMeta, PostCard, ProfileCard, ProfileLinks,
            ReportButton, TopBar, joined,
        },
        address, error_text,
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
            Missing { title: "No such person · SandHouse" }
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
        TopBar {}
        main { class: "profile-page", {body} }
        Footer {}
    }
}

#[component]
fn PublicProfile(profile: ProfileData, mine: bool, signed_in: bool) -> Element {
    let name = profile.user.display_name().to_owned();
    let user_id = profile.user.id;
    // Whether you've blocked them: loaded with the page, then whatever the
    // Block button last set.
    let loaded = use_server_future(use_reactive!(|user_id| async move {
        api::safety::has_blocked(user_id).await.unwrap_or(false)
    }))?;
    let mut changed = use_signal(|| None::<bool>);
    let blocked = changed().or_else(|| *loaded.read()).unwrap_or(false);

    let description = match profile.bio.as_deref().map(str::trim) {
        Some(bio) if !bio.is_empty() => wiki::excerpt(bio, DESCRIPTION_CHARS),
        _ => format!("{name} on SandHouse: their posts and the boards they're on."),
    };

    rsx! {
        PageMeta {
            title: "{name} · SandHouse",
            description,
            path: address(&Route::Profile { handle: profile.user.handle() }),
            image: profile.user.avatar_url.clone(),
            kind: "profile",
        }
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
                } else if blocked {
                    BlockButton { user_id, name: name.clone(), blocked, on_change: move |now| changed.set(Some(now)) }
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
                    if signed_in {
                        BlockButton { user_id, name: name.clone(), blocked, on_change: move |now| changed.set(Some(now)) }
                    }
                }
            },
        }
        if !mine && signed_in && !blocked {
            div { class: "profile-report",
                ReportButton { kind: ReportTarget::User, target: user_id }
            }
        }
        if blocked {
            p { class: "profile-blocked", "You blocked {name}. Their posts are hidden, and neither of you can message or friend the other." }
        } else {
            section { class: "profile-posts", "aria-labelledby": "profile-posts-heading",
                h2 { id: "profile-posts-heading", if mine { "Your posts" } else { "Posts" } }
                ProfilePosts { author: profile.user.id }
            }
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
