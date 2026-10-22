//! `/post`: write a post. What kind it is, a title, the description, tags
//! for who you're looking for, optionally a picture, and optionally a board
//! people can ask to join (one your role may post about, `can_post`);
//! "Post" sends it and goes back to the feed, where it's now on top.
//! "Create board" opens `/boards/new` in a new tab, so the draft stays put.
//!
//! `/post?board=<id>` (the board's "Post on Discover") starts with that
//! board picked, and its name and description as the title and text.
//!
//! The picture uploads as soon as it's picked, so the preview is what the
//! server made of it and posting doesn't wait on it. Unlike the account
//! page's photo form, this needs the wasm; the Post button stays disabled
//! until it has loaded.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    api,
    models::{
        board::MyBoards,
        post::{POST_IMAGE_MAX_BYTES, PostInput, PostKind},
        user::User,
    },
    ui::{
        Route,
        components::{Redirect, TagField, finish_tag_draft},
        error_text,
        pages::{FeedQuery, use_feed_memory},
        shell::use_my_boards,
    },
};

#[component]
pub fn NewPost(board: String) -> Element {
    let start: Option<Uuid> = board.parse().ok();
    let user = use_server_future(api::current_user)?;

    let body = match &*user.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        Some(Ok(Some(user))) => rsx! { Composer { user: user.clone(), start } },
        Some(Ok(None)) => rsx! { Redirect { to: Route::SignIn { error: String::new() } } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't check who's signed in: {err}" } },
    };

    rsx! {
        document::Title { "New post · SandHouse" }
        main { class: "compose-page",
            h1 { "New post" }
            {body}
            Link { class: "button button-ghost compose-back", to: Route::Feed { query: FeedQuery::default() }, "Back to the feed" }
        }
    }
}

#[component]
fn Composer(user: User, start: Option<Uuid>) -> Element {
    let mut kind = use_signal(|| None::<PostKind>);
    let mut title = use_signal(String::new);
    let mut body = use_signal(String::new);
    let tags = use_signal(Vec::<String>::new);
    // A tag still being typed; `submit` counts it too.
    let tag_draft = use_signal(String::new);
    let image_url = use_signal(|| None::<String>);
    let board = use_signal(|| start);
    // Started from a board: its name and description to begin with.
    use_future(move || async move {
        let Some(id) = start else {
            return;
        };
        if let Ok(found) = api::boards::board_preview(id).await {
            if title.peek().is_empty() {
                title.set(found.name.clone());
            }
            if body.peek().is_empty() && !found.description.is_empty() {
                body.set(found.description.clone());
            }
        }
    });
    let uploading = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut posting = use_signal(|| false);
    // Only true in the browser once the wasm runs; before that the form
    // can't upload or post.
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    let memory = use_feed_memory();

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if uploading() || posting() {
            return;
        }
        if let Err(err) = finish_tag_draft(tags, tag_draft) {
            error.set(Some(err));
            return;
        }
        let Some(kind) = kind() else {
            error.set(Some("pick what kind of post this is".into()));
            return;
        };
        let mut input = PostInput {
            kind,
            title: title(),
            body: body(),
            looking_for: tags(),
            image_url: image_url(),
        };
        // Same checks as the server, to answer without a round trip.
        input.normalize();
        if let Err(err) = input.validate() {
            error.set(Some(err));
            return;
        }

        error.set(None);
        posting.set(true);
        spawn(async move {
            match api::posts::create_post(input, board()).await {
                Ok(post) => {
                    memory.posted(post);
                    navigator().push(Route::Feed { query: FeedQuery::default() });
                }
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    posting.set(false);
                }
            }
        });
    };

    rsx! {
        form { class: "card form compose", onsubmit: submit,
            if user.username.is_none() {
                p { class: "compose-note",
                    "You haven't picked a username, so this will show as \"someone\". "
                    Link { to: Route::Account { notice: String::new() }, "Pick one" }
                }
            }

            label { r#for: "post-kind", "Kind" }
            select {
                id: "post-kind",
                name: "kind",
                required: true,
                onchange: move |evt| kind.set(PostKind::from_slug(&evt.value())),
                option { value: "", disabled: true, selected: kind().is_none(), "Pick one" }
                for option in PostKind::OFFERED {
                    option {
                        key: "{option.slug()}",
                        value: option.slug(),
                        selected: kind() == Some(option),
                        "{option.label()}"
                    }
                }
            }

            label { r#for: "post-title", "Title" }
            input {
                id: "post-title",
                name: "title",
                placeholder: "Walk the Camino de Santiago next spring",
                maxlength: "{PostInput::MAX_TITLE}",
                required: true,
                value: "{title}",
                oninput: move |evt| title.set(evt.value()),
            }

            label { r#for: "post-body", "Description" }
            textarea {
                id: "post-body",
                name: "body",
                rows: "8",
                placeholder: "What you want to do, where it's at, and what you'd like from whoever joins.",
                maxlength: "{PostInput::MAX_BODY}",
                required: true,
                value: "{body}",
                oninput: move |evt| body.set(evt.value()),
            }

            TagField {
                id: "post-tags",
                label: "Looking for",
                placeholder: "Rust, Pixel art, a drummer…",
                hint: format!("Skills or people you need, up to {}. Press Enter or type a comma after each.", PostInput::MAX_TAGS),
                tags,
                draft: tag_draft,
            }

            ImageField { image_url, uploading, enabled: hydrated() }

            BoardField { board }

            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            button {
                class: "button button-primary compose-submit",
                r#type: "submit",
                disabled: !hydrated() || uploading() || posting(),
                if posting() { "Posting…" } else if uploading() { "Uploading picture…" } else { "Post" }
            }
        }
    }
}

/// Which of your boards the post links, if any, and a button that starts
/// one in a new tab. Coming back to this tab refetches your boards, and picks
/// the one you just made if none is picked yet.
#[component]
fn BoardField(board: Signal<Option<Uuid>>) -> Element {
    let mut board = board;
    let my_boards = use_my_boards();
    let owned = postable_boards(my_boards.boards.read().as_ref());

    use_future(move || async move {
        let mut shown = document::eval(
            "document.addEventListener('visibilitychange', () => { if (!document.hidden) dioxus.send(true); });",
        );
        while shown.recv::<bool>().await.is_ok() {
            let before = postable_boards(my_boards.boards.peek().as_ref());
            my_boards.fetch().await;
            let after = postable_boards(my_boards.boards.peek().as_ref());
            if board.peek().is_none()
                && let Some((id, _)) = after.into_iter().rev().find(|new| !before.contains(new))
            {
                board.set(Some(id));
            }
        }
    });

    rsx! {
        label { r#for: "post-board", "Board (optional)" }
        div { class: "compose-board",
            select {
                id: "post-board",
                name: "board",
                onchange: move |evt| board.set(evt.value().parse().ok()),
                option { value: "", selected: board().is_none(), "None" }
                for (id, name) in owned {
                    option { key: "{id}", value: "{id}", selected: board() == Some(id), "{name}" }
                }
            }
            Link { class: "button button-ghost", to: Route::NewBoard {}, new_tab: true, "Create board" }
        }
    }
}

/// The boards a post of yours can link (public, and your role may post
/// about them), oldest first.
fn postable_boards(mine: Option<&MyBoards>) -> Vec<(Uuid, String)> {
    let Some(mine) = mine else {
        return Vec::new();
    };
    mine.boards
        .iter()
        .filter(|board| board.can_post)
        .map(|board| (board.id, board.name.clone()))
        .collect()
}

/// Pick a picture and it uploads straight away; then shows the preview and
/// a button to drop it.
#[component]
fn ImageField(image_url: Signal<Option<String>>, uploading: Signal<bool>, enabled: bool) -> Element {
    let mut image_url = image_url;
    let mut uploading = uploading;
    let mut error = use_signal(|| None::<String>);
    // Bumped after every pick, so the file input comes back empty and
    // picking the same file again still counts as a change.
    let mut picks = use_signal(|| 0u32);
    let max_mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);

    let pick = move |evt: FormEvent| {
        let Some(file) = evt.files().into_iter().next() else {
            return;
        };
        if file.size() > POST_IMAGE_MAX_BYTES as u64 {
            error.set(Some(format!("that file is too big; pictures can be up to {max_mb} MB")));
            picks += 1;
            return;
        }
        error.set(None);
        uploading.set(true);
        spawn(async move {
            match api::posts::upload_post_image(file.into()).await {
                Ok(url) => image_url.set(Some(url)),
                Err(err) => error.set(Some(error_text(&err))),
            }
            uploading.set(false);
            picks += 1;
        });
    };

    rsx! {
        span { class: "compose-label", id: "post-image-label", "Picture (optional)" }
        if let Some(url) = image_url() {
            div { class: "compose-image",
                img { src: "{url}", alt: "The picture you picked" }
                button {
                    class: "button button-ghost",
                    r#type: "button",
                    onclick: move |_| image_url.set(None),
                    "Remove picture"
                }
            }
        } else {
            input {
                key: "{picks}",
                class: "compose-file",
                r#type: "file",
                accept: "image/jpeg,image/png,image/webp,image/gif",
                "aria-labelledby": "post-image-label",
                "aria-describedby": "post-image-hint",
                disabled: !enabled || uploading(),
                onchange: pick,
            }
            p { id: "post-image-hint", class: "form-hint",
                if uploading() { "Uploading…" } else { "JPEG, PNG, WebP or GIF, up to {max_mb} MB." }
            }
        }
        if let Some(err) = error() {
            p { class: "form-error", role: "alert", "{err}" }
        }
    }
}
