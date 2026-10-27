//! `/p/<id>`: one post, where a card in the feed (or on a profile) goes.
//! All of it: the picture, the whole description, what they're looking
//! for, likes, the comments, and its board with who's on it. A back arrow
//! returns to where you came from, the feed as you left it.
//!
//! Closed posts still open here, marked as such; deleted ones, or ones by
//! someone blocked either way, are "not here".

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    api,
    models::{
        board::Board,
        post::{Comment, Post, PostStatus},
        safety::ReportTarget,
        wiki,
    },
    ui::{
        Route,
        components::{
            Avatar, BackButton, BoardTile, DESCRIPTION_CHARS, Footer, JoinButton, Missing, PageMeta, ReportButton, TopBar, ago,
            icon::{self, Icon},
        },
        address, error_text,
        pages::{FeedQuery, use_feed_memory},
    },
};

/// Members' faces shown with the board; the rest are a count.
const MAX_FACES: usize = 8;

/// Everything the page shows, loaded together.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Loaded {
    post: Post,
    comments: Vec<Comment>,
    /// The post's board in full, if it has one and it loaded.
    board: Option<Board>,
    /// Who's signed in.
    me: Option<Uuid>,
}

#[component]
pub fn PostPage(id: Uuid) -> Element {
    // Rendered on the server, so a shared link arrives filled in.
    let loaded = use_server_future(use_reactive!(|id| async move {
        let post = api::posts::get_post(id)
            .await
            .map_err(|err| (err.status == StatusCode::NOT_FOUND, error_text(&err)))?;
        let comments = api::posts::list_comments(id).await.map_err(|err| (false, error_text(&err)))?;
        // The post stands without it.
        let board = match &post.board {
            Some(board) => api::boards::board_preview(board.id).await.ok(),
            None => None,
        };
        let me = api::current_user().await.ok().flatten().map(|user| user.id);
        Ok::<_, (bool, String)>(Loaded { post, comments, board, me })
    }))?;

    let body = match &*loaded.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err((true, _))) => rsx! {
            Missing { title: "Post not found · SandHouse" }
            div { class: "feed-empty",
                p { "This post isn't here. It may have been deleted." }
            }
        },
        Some(Err((_, err))) => rsx! { p { class: "feed-note feed-error", "Couldn't load this post: {err}" } },
        // Keyed, so going from one post to another starts fresh.
        Some(Ok(loaded)) => rsx! { PostDetail { key: "{loaded.post.id}", loaded: loaded.clone() } },
    };

    rsx! {
        TopBar {}
        main { class: "post-page",
            BackButton { fallback: Route::Feed { query: FeedQuery::default() } }
            {body}
        }
        Footer {}
    }
}

#[component]
fn PostDetail(loaded: Loaded) -> Element {
    let Loaded { post, comments, board, me } = loaded;
    let author = post.author.display_name().to_owned();
    let profile = Route::Profile { handle: post.author.handle() };
    // Its picture, or else its board's, for link previews.
    let image = post.image_url.clone().or_else(|| post.board.as_ref().and_then(|board| board.image_url.clone()));

    rsx! {
        PageMeta {
            title: "{post.title} · SandHouse",
            description: wiki::excerpt(&post.body, DESCRIPTION_CHARS),
            path: address(&Route::PostPage { id: post.id }),
            image,
            kind: "article",
        }
        article { class: "card post-full",
            if let Some(url) = &post.image_url {
                img { class: "post-full-image", src: "{url}", alt: "" }
            }
            div { class: "post-full-main",
                header { class: "post-head",
                    Link { class: "post-author-photo", to: profile.clone(), tabindex: "-1", "aria-hidden": "true",
                        Avatar { user_id: post.author.id, url: post.author.avatar_url.clone(), size: 36 }
                    }
                    div { class: "post-meta",
                        Link { class: "post-author", to: profile, "{author}" }
                        time { class: "post-sub", datetime: "{post.created_at.to_rfc3339()}",
                            "{ago(post.created_at)}"
                        }
                    }
                    span { class: "prop",
                        span { class: "prop-dot", "aria-hidden": "true" }
                        "{post.kind.label()}"
                    }
                }
                if post.status == PostStatus::Closed {
                    p { class: "post-full-closed", "No longer looking for people." }
                }
                h1 { class: "post-full-title", "{post.title}" }
                p { class: "post-full-body", "{post.body}" }
                if !post.looking_for.is_empty() {
                    div { class: "post-full-wants",
                        span { class: "post-wants-label", "Looking for" }
                        ul { class: "tags",
                            for tag in &post.looking_for {
                                li { class: "tag", key: "{tag}", "{tag}" }
                            }
                        }
                    }
                }
            }
            footer { class: "post-full-foot",
                LikeButton { post_id: post.id, liked: post.liked, count: post.like_count }
                if !post.mine {
                    Link {
                        class: "button button-ghost button-small",
                        to: Route::NewMessage { handle: post.author.handle() },
                        Icon { paths: icon::CHAT, size: 16 }
                        "Message {author}"
                    }
                    div { class: "post-full-report",
                        ReportButton { kind: ReportTarget::Post, target: post.id }
                    }
                }
            }
        }

        if let Some(summary) = &post.board {
            BoardSection {
                id: summary.id,
                name: summary.name.clone(),
                member_count: summary.member_count,
                membership: summary.membership,
                pending_count: summary.pending_count,
                join_policy: summary.join_policy,
                board,
            }
        }

        Comments { post_id: post.id, initial: comments, me, moderate: post.mine }
    }
}

/// Like, or take it back. Signed out, a click goes to sign in.
#[component]
fn LikeButton(post_id: Uuid, liked: bool, count: i64) -> Element {
    let memory = use_feed_memory();
    let mut liked = use_signal(|| liked);
    let mut count = use_signal(|| count);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    // Shown straight away, and put back if it fails.
    let mut show = move |on: bool| {
        liked.set(on);
        count += if on { 1 } else { -1 };
    };
    let toggle = move |_| {
        if busy() {
            return;
        }
        let like = !liked();
        show(like);
        busy.set(true);
        spawn(async move {
            let result = match like {
                true => api::posts::like_post(post_id).await,
                false => api::posts::unlike_post(post_id).await,
            };
            match result {
                Ok(()) => {
                    error.set(None);
                    let (liked, count) = (liked(), count());
                    memory.update_post(post_id, |post| {
                        post.liked = liked;
                        post.like_count = count;
                    });
                }
                Err(err) if err.status == StatusCode::UNAUTHORIZED => {
                    show(!like);
                    navigator().push(Route::SignIn { error: String::new() });
                }
                Err(err) => {
                    show(!like);
                    error.set(Some(error_text(&err)));
                }
            }
            busy.set(false);
        });
    };

    let label = if liked() { "Unlike" } else { "Like" };
    rsx! {
        button {
            class: if liked() { "button button-ghost button-small like-button like-button-on" } else { "button button-ghost button-small like-button" },
            r#type: "button",
            "aria-pressed": liked(),
            "aria-label": "{label} ({count} likes)",
            onclick: toggle,
            span { "aria-hidden": "true", "♥" }
            "{count}"
        }
        if let Some(err) = error() {
            span { class: "post-full-error", role: "alert", "{err}" }
        }
    }
}

/// The post's board: who started it, who's on it, and the way in. Without
/// `board` (it didn't load), what the post itself knows.
#[component]
fn BoardSection(
    id: Uuid,
    name: String,
    member_count: i64,
    membership: crate::models::board::Membership,
    pending_count: i64,
    join_policy: crate::models::board::JoinPolicy,
    board: Option<Board>,
) -> Element {
    let route = Route::BoardPage { id };
    let members = board.as_ref().map(|board| board.members.clone()).unwrap_or_default();
    let extra = members.len().saturating_sub(MAX_FACES);

    rsx! {
        section { class: "card post-full-board", "aria-label": "Board",
            div { class: "post-full-board-head",
                Link { class: "post-full-board-tile", to: route.clone(), tabindex: "-1", "aria-hidden": "true",
                    BoardTile {
                        id,
                        name: name.clone(),
                        size: 44,
                        image: board.as_ref().and_then(|board| board.look.image_url.clone()),
                        color: board.as_ref().and_then(|board| board.look.color),
                    }
                }
                div { class: "post-full-board-title",
                    Link { class: "post-full-board-name", to: route.clone(), "{name}" }
                    p { class: "board-sub",
                        if let Some(board) = &board {
                            "Started by "
                            Link { to: Route::Profile { handle: board.owner.handle() }, "{board.owner.display_name()}" }
                            " · "
                        }
                        if member_count == 1 { "1 member" } else { "{member_count} members" }
                    }
                }
                div { class: "post-full-board-actions",
                    JoinButton { board_id: id, membership, pending_count, join_policy }
                }
            }
            if !members.is_empty() {
                ul { class: "post-full-faces", "aria-label": "Members",
                    for member in members.iter().take(MAX_FACES) {
                        li { key: "{member.id}",
                            Link { to: Route::Profile { handle: member.handle() }, title: "{member.display_name()}",
                                "aria-label": "{member.display_name()}",
                                Avatar { user_id: member.id, url: member.avatar_url.clone(), size: 32 }
                            }
                        }
                    }
                    if extra > 0 {
                        li { class: "post-full-faces-more", "+{extra}" }
                    }
                }
            }
        }
    }
}

/// The comments, oldest first, and a box to add one. You can delete your
/// own; `moderate` (it's your post) lets you delete anyone's.
#[component]
fn Comments(post_id: Uuid, initial: Vec<Comment>, me: Option<Uuid>, moderate: bool) -> Element {
    let memory = use_feed_memory();
    let mut comments = use_signal(|| initial);
    let mut draft = use_signal(String::new);
    let mut sending = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    let count_changed = move || {
        let count = comments.read().len() as i64;
        memory.update_post(post_id, |post| post.comment_count = count);
    };

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let body = draft().trim().to_owned();
        if sending() || body.is_empty() {
            return;
        }
        if let Err(err) = Comment::validate_body(&body) {
            error.set(Some(err));
            return;
        }
        sending.set(true);
        spawn(async move {
            match api::posts::add_comment(post_id, body).await {
                Ok(comment) => {
                    comments.write().push(comment);
                    count_changed();
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
            sending.set(false);
        });
    };

    let delete = move |id: Uuid| {
        spawn(async move {
            match api::posts::delete_comment(id).await {
                Ok(()) => {
                    comments.write().retain(|comment| comment.id != id);
                    count_changed();
                    error.set(None);
                }
                Err(err) => error.set(Some(error_text(&err))),
            }
        });
    };

    let count = comments.read().len();
    rsx! {
        section { class: "card post-full-comments", "aria-labelledby": "comments-title",
            h2 { id: "comments-title", class: "post-full-comments-title",
                if count == 1 { "1 comment" } else { "{count} comments" }
            }
            if count == 0 {
                p { class: "post-full-quiet", "No comments yet." }
            }
            ul { class: "comments",
                for comment in comments.read().iter() {
                    li { class: "comment", key: "{comment.id}",
                        Link { class: "comment-photo", to: Route::Profile { handle: comment.author.handle() },
                            tabindex: "-1", "aria-hidden": "true",
                            Avatar { user_id: comment.author.id, url: comment.author.avatar_url.clone(), size: 28 }
                        }
                        div { class: "comment-main",
                            div { class: "comment-head",
                                Link { class: "comment-author", to: Route::Profile { handle: comment.author.handle() },
                                    "{comment.author.display_name()}"
                                }
                                time { class: "post-sub", datetime: "{comment.created_at.to_rfc3339()}",
                                    "{ago(comment.created_at)}"
                                }
                                if moderate || me == Some(comment.author.id) {
                                    {
                                        let id = comment.id;
                                        rsx! {
                                            button {
                                                class: "comment-delete",
                                                r#type: "button",
                                                title: "Delete comment",
                                                "aria-label": "Delete comment",
                                                onclick: move |_| delete(id),
                                                Icon { paths: icon::TRASH, size: 15 }
                                            }
                                        }
                                    }
                                }
                            }
                            p { class: "comment-body", "{comment.body}" }
                        }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            if me.is_some() {
                form { class: "form comment-form", onsubmit: submit,
                    textarea {
                        id: "comment-body",
                        "aria-label": "Add a comment",
                        rows: "3",
                        placeholder: "Add a comment…",
                        maxlength: "{Comment::MAX_BODY}",
                        value: "{draft}",
                        oninput: move |evt| draft.set(evt.value()),
                    }
                    button {
                        class: "button button-primary button-small",
                        r#type: "submit",
                        disabled: !hydrated() || sending() || draft.read().trim().is_empty(),
                        if sending() { "Posting…" } else { "Comment" }
                    }
                }
            } else {
                p { class: "post-full-quiet",
                    Link { to: Route::SignIn { error: String::new() }, "Sign in" }
                    " to comment."
                }
            }
        }
    }
}
