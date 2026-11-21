//! `/u/<handle>`: someone's public profile and their posts. The handle is
//! their username, or their id if they haven't picked one (see
//! `PublicUser::handle`).

use dioxus::prelude::*;
use futures_util::future::join;
use serde::{Deserialize, Serialize};

use crate::{
    Route, address,
    cache::{Key, use_cached, use_refreshed},
    components::{
        Avatar, BlockButton, DESCRIPTION_CHARS, Dropdown, Footer, FriendButton, InviteItems, LoadError, Loading,
        LoadingBoundary, Missing, PageMeta, PostCard, ProfileCard, ProfileLinks, ReportButton, TopBar, joined,
    },
    error_text,
    shell::use_me,
};
use models::{friend::Friendship, post::Post, safety::ReportTarget, user::Profile as ProfileData, wiki};

#[component]
pub fn Profile(handle: String) -> Element {
    rsx! {
        TopBar {}
        main { class: "profile-page look-glass", LoadingBoundary { ProfileLoader { handle } } }
        Footer {}
    }
}

/// Everything the profile shows, loaded together.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Loaded {
    profile: ProfileData,
    /// Whether you've blocked them.
    blocked: bool,
    /// Where you and they stand, signed in and not looking at yourself.
    friendship: Option<Friendship>,
    /// Their posts. The card stands without them.
    posts: Result<Vec<Post>, String>,
}

#[component]
fn ProfileLoader(handle: String) -> Element {
    let my_id = use_me().map(|user| user.id);
    let signed_in = my_id.is_some();
    // Rendered on the server like the feed, so a shared profile link
    // arrives filled in. Seen before, it shows at once, from the cache,
    // while it's fetched again.
    let loaded = use_cached(
        (handle.clone(), signed_in),
        |(handle, _)| Key::Profile(handle.clone()),
        Option::is_some,
        load_profile,
    )?;
    let shown = use_refreshed(&loaded, (handle, signed_in), |_| false, load_profile);

    match shown.result {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load this profile", err } },
        Some(Ok(None)) => rsx! {
            Missing { title: "No such person · SandHouse" }
            div { class: "feed-empty",
                p { "Nobody here goes by that name." }
                Link { to: Route::discover(), "Back to the feed" }
            }
        },
        // Keyed, so another profile doesn't keep this one's Block clicks.
        Some(Ok(Some(found))) => rsx! {
            PublicProfile {
                key: "{found.profile.user.id}",
                mine: my_id == Some(found.profile.user.id),
                loaded: found,
                signed_in,
            }
        },
    }
}

/// Who they are; then, side by side, their posts and what's between you
/// and them (only when there's a you). `None`: nobody goes by `handle`.
async fn load_profile((handle, signed_in): (String, bool)) -> Result<Option<Loaded>, String> {
    let Some(profile) = api::profiles::profile(handle).await.map_err(|err| error_text(&err))? else {
        return Ok(None);
    };
    let id = profile.user.id;
    let posts = async { api::posts::list_posts(None, None, Some(id), None).await.map_err(|err| error_text(&err)) };
    let between = async {
        if !signed_in {
            return (false, None);
        }
        let (blocked, friendship) = join(api::safety::has_blocked(id), api::friends::friendship(id)).await;
        (blocked.unwrap_or(false), friendship.ok().flatten())
    };
    let (posts, (blocked, friendship)) = join(posts, between).await;
    Ok(Some(Loaded { profile, blocked, friendship, posts }))
}

#[component]
fn PublicProfile(loaded: Loaded, mine: bool, signed_in: bool) -> Element {
    let Loaded { profile, blocked: loaded_blocked, friendship, posts } = loaded;
    let name = profile.user.display_name().to_owned();
    let user_id = profile.user.id;
    // Whether you've blocked them: as loaded, then whatever the Block
    // button last set.
    let mut changed = use_signal(|| None::<bool>);
    let blocked = changed().unwrap_or(loaded_blocked);
    // What came of the last invite onto a board.
    let invite_said = use_signal(|| None::<String>);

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
                        Link { class: "button button-primary button-small", to: Route::NewMessage { handle: profile.user.handle(), about: String::new() }, "Message" }
                    } else {
                        Link { class: "button button-primary button-small", to: Route::sign_in(), "Message" }
                    }
                    FriendButton { user_id: profile.user.id, signed_in, status: friendship }
                    if signed_in {
                        Dropdown {
                            id: "profile-invite",
                            class: "button button-ghost button-small",
                            label: "Invite {name} to a board",
                            align_end: true,
                            trigger: rsx! { "Invite to a board" },
                            InviteItems { user_id, name: name.clone(), said: invite_said }
                        }
                    } else {
                        Link { class: "button button-ghost button-small", to: Route::sign_in(), "Invite to a board" }
                    }
                    if signed_in {
                        BlockButton { user_id, name: name.clone(), blocked, on_change: move |now| changed.set(Some(now)) }
                    }
                }
            },
        }
        if let Some(said) = invite_said() {
            p { class: "profile-said", role: "status", "{said}" }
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
                ProfilePosts { posts }
            }
        }
    }
}

#[component]
fn ProfilePosts(posts: Result<Vec<Post>, String>) -> Element {
    match posts {
        Err(err) => rsx! { LoadError { what: "load posts", err } },
        Ok(posts) if posts.is_empty() => rsx! { p { class: "profile-posts-empty", "Nothing posted yet." } },
        Ok(posts) => rsx! {
            div { class: "posts",
                for post in posts {
                    PostCard { key: "{post.id}", post: post.clone() }
                }
            }
        },
    }
}
