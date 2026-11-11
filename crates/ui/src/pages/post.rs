//! `/p/<id>`: one post, where a card in the feed (or on a profile) goes.
//! All of it: the picture, the whole description, what they're looking
//! for, the comments, and its board with who's on it. On laptops and up the
//! comments sit in a column to the right of the post. A back arrow
//! returns to where you came from, the feed as you left it.
//!
//! Closed posts still open here, marked as such; deleted ones, or ones by
//! someone blocked either way, are "not here".

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use models::{
    board::Board,
    post::{Comment, Post, PostStatus},
    safety::ReportTarget,
    wiki,
};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        Avatar, BackButton, BoardTile, DESCRIPTION_CHARS, Footer, ErrorLine, JoinButton, LoadError, Loading, LoadingBoundary, Missing, PageMeta, ReportButton, TopBar, ago,
        not_found, use_mutation,
        icon::{self, Icon},
    },
    address, error_text,
    shell::use_me,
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
}

#[component]
pub fn PostPage(id: Uuid) -> Element {
    rsx! {
        TopBar {}
        main { class: "post-page look-glass",
            BackButton { fallback: Route::discover() }
            LoadingBoundary { PostLoader { id } }
        }
        Footer {}
    }
}

#[component]
fn PostLoader(id: Uuid) -> Element {
    // Rendered on the server, so a shared link arrives filled in.
    let Some(loaded) = use_reloaded(use_reactive!(|id| async move {
        let post = api::posts::get_post(id).await.map_err(not_found)?;
        let comments = api::posts::list_comments(id).await.map_err(|err| (false, error_text(&err)))?;
        // The post stands without it.
        let board = match &post.board {
            Some(board) => api::boards::board_preview(board.id).await.ok(),
            None => None,
        };
        Ok::<_, (bool, String)>(Loaded { post, comments, board })
    }))?
    else {
        return rsx! { Loading {} };
    };

    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err((true, _))) => rsx! {
            Missing { title: "Post not found · SandHouse" }
            div { class: "feed-empty",
                p { "This post isn't here. It may have been deleted." }
            }
        },
        Some(Err((_, err))) => rsx! { LoadError { what: "load this post", err } },
        // Keyed, so going from one post to another starts fresh.
        Some(Ok(loaded)) => rsx! { PostDetail { key: "{loaded.post.id}", loaded: loaded.clone() } },
    }
}

#[component]
fn PostDetail(loaded: Loaded) -> Element {
    let Loaded { post, comments, board } = loaded;
    let me = use_me().map(|user| user.id);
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
        div { class: "post-layout",
            div { class: "post-layout-main",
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
                            span { class: "prop prop-kind",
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
                        if !post.mine {
                            Link {
                                class: "button button-ghost button-small",
                                to: Route::NewMessage { handle: post.author.handle(), about: String::new() },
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
            }

            Comments { post_id: post.id, initial: comments, me, moderate: post.mine }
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
    membership: models::board::Membership,
    pending_count: i64,
    join_policy: models::board::JoinPolicy,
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

/// The comments, oldest first, and a box to add one, dressed as the chat
/// is (channel.css): each a message row with its photo, name and when, and
/// a bar on hover (a tap, on touch screens) to delete it; the box is the
/// chat's, Enter to send and Shift Enter for a new line. You can delete
/// your own; `moderate` (it's your post) lets you delete anyone's.
#[component]
fn Comments(post_id: Uuid, initial: Vec<Comment>, me: Option<Uuid>, moderate: bool) -> Element {
    let mut comments = use_signal(|| initial);
    let mut draft = use_signal(String::new);
    let send = use_mutation();
    // The comment last tapped, whose bar a touch screen shows.
    let mut active = use_signal(|| None::<Uuid>);
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    let mut submit = move || {
        let body = draft().trim().to_owned();
        if send.busy() || body.is_empty() {
            return;
        }
        if let Err(err) = Comment::validate_body(&body) {
            send.fail(err);
            return;
        }
        send.run(api::posts::add_comment(post_id, body), move |comment| {
            comments.write().push(comment);
            draft.set(String::new());
        });
    };

    let delete = move |id: Uuid| {
        spawn(async move {
            match api::posts::delete_comment(id).await {
                Ok(()) => {
                    comments.write().retain(|comment| comment.id != id);
                    send.clear();
                }
                Err(err) => send.fail(error_text(&err)),
            }
        });
    };

    let count = comments.read().len();
    rsx! {
        section { class: "card post-full-comments", "aria-labelledby": "comments-title",
            h2 { id: "comments-title", class: "post-full-comments-title",
                "Comments"
                if count > 0 {
                    span { class: "post-full-comments-count", "{count}" }
                }
            }
            div { class: "post-full-comments-list", role: "log", "aria-labelledby": "comments-title",
                if count == 0 {
                    p { class: "post-full-quiet post-full-comments-empty", "No comments yet." }
                }
                for comment in comments.read().iter() {
                    {
                        let id = comment.id;
                        let profile = Route::Profile { handle: comment.author.handle() };
                        let on = active() == Some(id);
                        rsx! {
                            div {
                                key: "{id}",
                                class: if on { "ch-msg ch-msg-head ch-msg-on" } else { "ch-msg ch-msg-head" },
                                onclick: move |_| active.set((!on).then_some(id)),
                                Link { class: "ch-msg-avatar", to: profile.clone(), tabindex: "-1", "aria-hidden": "true",
                                    Avatar { user_id: comment.author.id, url: comment.author.avatar_url.clone(), size: 36 }
                                }
                                div { class: "ch-msg-main",
                                    div { class: "ch-msg-meta",
                                        Link { class: "ch-msg-name", to: profile, "{comment.author.display_name()}" }
                                        time { class: "ch-msg-time", datetime: "{comment.created_at.to_rfc3339()}",
                                            "{ago(comment.created_at)}"
                                        }
                                    }
                                    p { class: "ch-msg-body post-comment-body", "{comment.body}" }
                                }
                                if moderate || me == Some(comment.author.id) {
                                    div { class: "ch-msg-tools", role: "toolbar", "aria-label": "Comment actions",
                                        button {
                                            class: "ch-tool ch-tool-delete",
                                            r#type: "button",
                                            title: "Delete comment",
                                            "aria-label": "Delete comment",
                                            onclick: move |evt| {
                                                evt.stop_propagation();
                                                delete(id);
                                            },
                                            Icon { paths: icon::TRASH, size: 16 }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if me.is_some() {
                form {
                    class: "post-comment-composer",
                    onsubmit: move |evt: FormEvent| {
                        evt.prevent_default();
                        submit();
                    },
                    ErrorLine { error: send.error(), class: "form-error ch-error" }
                    div { class: "ch-box",
                        textarea {
                            id: "comment-body",
                            class: "ch-input",
                            rows: "1",
                            placeholder: "Add a comment…",
                            "aria-label": "Add a comment",
                            maxlength: "{Comment::MAX_BODY}",
                            disabled: send.busy(),
                            value: "{draft}",
                            oninput: move |evt| draft.set(evt.value()),
                            onkeydown: move |evt: KeyboardEvent| {
                                let plain = !evt.modifiers().contains(Modifiers::SHIFT) && !evt.is_composing();
                                if evt.key() == Key::Enter && plain {
                                    evt.prevent_default();
                                    submit();
                                }
                            },
                        }
                        button {
                            class: "ch-send",
                            r#type: "submit",
                            title: "Comment",
                            "aria-label": "Comment",
                            disabled: !hydrated() || send.busy() || draft.read().trim().is_empty(),
                            Icon { paths: icon::SEND, size: 18 }
                        }
                    }
                }
            } else {
                ErrorLine { error: send.error() }
                p { class: "post-full-quiet post-comment-composer",
                    Link { to: Route::sign_in(), "Sign in" }
                    " to comment."
                }
            }
        }
    }
}
