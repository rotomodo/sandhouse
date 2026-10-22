//! The Posts tab: the posts about the board on Discover, open and closed.
//! Those who change the board's settings can take the board off a post
//! (the post stays up, without it); a post's author can close or reopen
//! it from here too.

use dioxus::prelude::*;
use uuid::Uuid;

use super::capitalized;
use crate::{
    api,
    models::{
        board::{BoardPost, Permission, Visibility},
        post::PostStatus,
    },
    ui::{
        Route,
        components::{Avatar, ago},
        error_text,
        pages::board::use_board,
    },
};

#[component]
pub(super) fn Posts() -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut posts = use_resource(move || async move { api::boards::board_posts(board).await.map_err(|err| error_text(&err)) });

    let list = match &*posts.read() {
        None => rsx! { p { class: "settings-hint", "Loading…" } },
        Some(Err(err)) => rsx! { p { class: "form-error", "Couldn't load the posts: {err}" } },
        Some(Ok(list)) if list.is_empty() => rsx! {
            p { class: "settings-hint", "Nobody has posted about the board yet." }
        },
        Some(Ok(list)) => rsx! {
            ul { class: "bs-posts",
                for post in list.clone() {
                    PostRow { key: "{post.id}", board, post, on_change: move |_| posts.restart() }
                }
            }
        },
    };

    let (public, can_post) = {
        let shown = ctx.board.read();
        (shown.visibility == Visibility::Public, shown.can(Permission::Post))
    };
    rsx! {
        section { class: "card settings-section",
            div { class: "bs-section-head",
                h2 { "Posts about the board" }
                if can_post && public {
                    Link { class: "button button-primary button-small", to: Route::NewPost { board: board.to_string() }, "Write a post" }
                }
            }
            if can_post && !public {
                p { class: "settings-hint", "Private boards can't be posted about. Make the board public in Access to write one." }
            }
            p { class: "settings-hint", "Posts on Discover that link the board, so people can find it and ask to join. Closed posts are off Discover but still on their own page." }
            {list}
        }
    }
}

#[component]
fn PostRow(board: Uuid, post: BoardPost, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let id = post.id;
    let can_unlink = ctx.can(Permission::Settings);
    let author = post.author.display_name().to_owned();

    let unlink = move |_| {
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::boards::unlink_board_post(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };
    let open = post.open;
    let toggle = move |_| {
        busy.set(true);
        error.set(None);
        let status = if open { PostStatus::Closed } else { PostStatus::Open };
        spawn(async move {
            match api::posts::set_post_status(id, status).await {
                Ok(()) => on_change.call(()),
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        li { class: "bs-post",
            Avatar { user_id: post.author.id, url: post.author.avatar_url.clone(), size: 28 }
            div { class: "bs-post-text",
                Link { class: "bs-post-title", to: Route::PostPage { id }, "{post.title}" }
                span { class: "bs-post-meta",
                    "{author} · {ago(post.created_at)}"
                    if !post.open { " · Closed" }
                }
            }
            div { class: "bs-post-actions",
                if post.mine {
                    button { class: "button button-ghost button-small", r#type: "button", disabled: busy(), onclick: toggle,
                        if post.open { "Close" } else { "Reopen" }
                    }
                }
                if can_unlink {
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        disabled: busy(),
                        title: "The post stays up, without the board.",
                        onclick: unlink,
                        "Unlink"
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
        }
    }
}
