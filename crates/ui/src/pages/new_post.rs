//! Writing a post: what kind it is, a title, the description, optionally a
//! board people can ask to join (one your role may post about, `can_post`)
//! and optionally a picture. "Post" sends it and opens it.
//!
//! On laptops and up it's a dialog over the page you're on
//! (`NewPostButton`); on tablets and phones, and from a link, it's `/post`,
//! a screen of its own with a way back. `/post?board=<id>` (the board's
//! "Post on Discover") starts with that board picked, and its name and
//! description as the title and text. "Create board" opens `/boards/new` in
//! a new tab, so the draft stays put.
//!
//! The picture uploads as soon as it's picked, so posting doesn't wait on
//! it. This needs the wasm; the Post button stays disabled until it has
//! loaded.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::{
    Route,
    components::{
        BackButton, DropdownField, DropdownItem, ErrorLine, Mutation, PopoverDialog, RequireSignIn,
        icon::{self, Icon},
        popover, take_picked_files, use_mutation,
    },
    error_text,
    pages::use_feed_memory,
    shell::{use_me, use_my_boards},
};
use models::{
    board::MyBoards,
    post::{POST_IMAGE_MAX_BYTES, Post, PostInput, PostKind},
};

/// The dialog's id; one per page.
const DIALOG: &str = "new-post";

#[component]
pub fn NewPost(board: String) -> Element {
    let start: Option<Uuid> = board.parse().ok();
    rsx! {
        document::Title { "New post · SandHouse" }
        main { class: "compose-page",
            BackButton { fallback: Route::discover() }
            h1 { "New post" }
            RequireSignIn {
                Composer {
                    start,
                    // Replaced, so Back from the post doesn't open the form again.
                    on_posted: move |post: Post| {
                        navigator().replace(Route::PostPage { id: post.id });
                    },
                }
            }
        }
    }
}

/// A button that writes a post, about `board` if given: on laptops and up
/// it opens the dialog here, on smaller screens it goes to `/post` (the
/// one shown is up to compose.css). Signed out, it's only the link, which
/// asks you to sign in. `class` and `title` go on both; `children` are its
/// face.
#[component]
pub fn NewPostButton(
    #[props(default)] board: Option<Uuid>,
    class: &'static str,
    #[props(default)] title: &'static str,
    children: Element,
) -> Element {
    let signed_in = use_me().is_some();
    let to = Route::NewPost { board: board.map(|id| id.to_string()).unwrap_or_default() };
    let link_class = if signed_in { format!("{class} new-post-link") } else { class.to_owned() };
    rsx! {
        Link { class: link_class, to, title, {children.clone()} }
        if signed_in {
            button { class: "{class} new-post-open", r#type: "button", title, "popovertarget": DIALOG, {children} }
            PopoverDialog { id: DIALOG, class: "compose-dialog", title: "New post",
                Composer {
                    start: board,
                    on_posted: move |post: Post| {
                        popover::hide(DIALOG);
                        navigator().push(Route::PostPage { id: post.id });
                    },
                }
            }
        }
    }
}

/// The form itself, on the page or in the dialog. `start` is the board to
/// begin with; `on_posted` gets the post once it's up.
#[component]
fn Composer(start: Option<Uuid>, on_posted: EventHandler<Post>) -> Element {
    let no_username = use_me().is_some_and(|user| user.username.is_none());
    let mut kind = use_signal(|| None::<PostKind>);
    let mut title = use_signal(String::new);
    let mut body = use_signal(String::new);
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
    let post = use_mutation();
    // Only true in the browser once the wasm runs; before that the form
    // can't upload or post.
    let hydrated = crate::components::use_hydrated();
    let memory = use_feed_memory();

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if uploading() || post.busy() {
            return;
        }
        let Some(kind) = kind() else {
            post.fail("pick what kind of post this is");
            return;
        };
        let mut input = PostInput { kind, title: title(), body: body(), image_url: image_url() };
        // Same checks as the server, to answer without a round trip.
        input.normalize();
        if let Err(err) = input.validate() {
            post.fail(err);
            return;
        }

        post.clear();
        post.run(api::posts::create_post(input, board()), move |posted| {
            // On top of the feed, next time it's shown.
            memory.posted(posted.clone());
            on_posted.call(posted);
        });
    };

    rsx! {
        form { class: "card form compose", onsubmit: submit,
            if no_username {
                p { class: "compose-note",
                    "You haven't picked a username, so this will show as \"someone\". "
                    Link { to: Route::Account { notice: String::new() }, "Pick one" }
                }
            }

            span { class: "compose-label", "Kind" }
            DropdownField { id: "post-kind", label: "Kind", text: kind().map(|kind| kind.label().to_string()),
                for option in PostKind::OFFERED {
                    DropdownItem { key: "{option.slug()}", selected: kind() == Some(option), onclick: move |_| kind.set(Some(option)),
                        span { class: "dropdown-item-text", "{option.label()}" }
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
                rows: "5",
                placeholder: "What you're building and who you're looking for",
                maxlength: "{PostInput::MAX_BODY}",
                required: true,
                value: "{body}",
                oninput: move |evt| body.set(evt.value()),
            }

            BoardField { board }

            ImageField { image_url }

            ErrorLine { error: post.error() }
            div { class: "compose-foot",
                ImagePicker { image_url, uploading, enabled: hydrated(), post }
                button {
                    class: "button button-primary compose-submit",
                    r#type: "submit",
                    disabled: !hydrated() || uploading() || post.busy(),
                    if post.busy() { "Posting…" } else if uploading() { "Uploading picture…" } else { "Post" }
                }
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

    // Listens until anything is sent, when this goes.
    let shown = use_hook(|| {
        document::eval(
            "const listener = () => { if (!document.hidden) dioxus.send(true); };
             document.addEventListener('visibilitychange', listener);
             await dioxus.recv();
             document.removeEventListener('visibilitychange', listener);",
        )
    });
    use_drop(move || {
        let _ = shown.send(true);
    });
    use_future(move || async move {
        let mut shown = shown;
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
        span { class: "compose-label", "Board (optional)" }
        div { class: "compose-board",
            DropdownField {
                id: "post-board",
                label: "Board",
                text: Some(owned.iter().find(|(id, _)| board() == Some(*id)).map_or("None".to_string(), |(_, name)| name.clone())),
                DropdownItem { selected: board().is_none(), onclick: move |_| board.set(None),
                    span { class: "dropdown-item-text", "None" }
                }
                for (id, name) in owned.clone() {
                    DropdownItem { key: "{id}", selected: board() == Some(id), onclick: move |_| board.set(Some(id)),
                        span { class: "dropdown-item-text", "{name}" }
                    }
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
    mine.boards.iter().filter(|board| board.can_post).map(|board| (board.id, board.name.clone())).collect()
}

/// The picture picked, small, with a button to drop it.
#[component]
fn ImageField(image_url: Signal<Option<String>>) -> Element {
    let mut image_url = image_url;
    let Some(url) = image_url() else {
        return rsx! {};
    };
    rsx! {
        div { class: "compose-image",
            img { src: "{url}", alt: "The picture you picked" }
            button {
                class: "button button-ghost button-small",
                r#type: "button",
                onclick: move |_| image_url.set(None),
                Icon { paths: icon::TRASH, size: 14 }
                "Remove"
            }
        }
    }
}

/// The picture button, beside Post: pick one and it uploads straight away.
/// Its errors go on the form's line (`post`).
#[component]
fn ImagePicker(image_url: Signal<Option<String>>, uploading: Signal<bool>, enabled: bool, post: Mutation) -> Element {
    let mut image_url = image_url;
    let mut uploading = uploading;
    // Bumped after every pick, so the file input comes back empty and
    // picking the same file again still counts as a change.
    let mut picks = use_signal(|| 0u32);
    let max_mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
    let label = if image_url().is_some() { "Change picture" } else { "Add a picture" };

    let pick = move |evt: FormEvent| {
        take_picked_files(&evt, move |files| {
            let Some(file) = files.into_iter().next() else {
                return;
            };
            if file.size() > POST_IMAGE_MAX_BYTES as u64 {
                post.fail(format!("that picture is too big; they can be up to {max_mb} MB"));
                picks += 1;
                return;
            }
            post.clear();
            uploading.set(true);
            spawn(async move {
                match api::posts::upload_post_image(file.into()).await {
                    Ok(url) => image_url.set(Some(url)),
                    Err(err) => post.fail(error_text(&err)),
                }
                uploading.set(false);
                picks += 1;
            });
        })
    };

    rsx! {
        // The input itself takes the tap (a label around it), as the iOS
        // app's picker opens only for one (see the chat's composer).
        label { class: "ch-attach compose-picture", title: "{label} (JPEG, PNG, WebP or GIF, up to {max_mb} MB)",
            Icon { paths: icon::IMAGE, size: 18 }
            input {
                key: "{picks}",
                class: "visually-hidden",
                r#type: "file",
                accept: "image/jpeg,image/png,image/webp,image/gif",
                "aria-label": label,
                disabled: !enabled || uploading(),
                onchange: pick,
            }
        }
    }
}
