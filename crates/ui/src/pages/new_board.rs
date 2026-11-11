//! `/boards/new`: start a board. Just a name for now; "Create board" makes
//! it, with you as the owner, and opens it. The new-post page links here in
//! a new tab, and picks the board up when you come back (see
//! `new_post::BoardField`).
//!
//! Like the new-post page, this needs the wasm; the button stays disabled
//! until it has loaded. Until your email is confirmed it's a note saying so
//! instead (`components::VerifyEmailNote`); the shell's "Start a board"
//! buttons open the same note without coming here.
//!
//! Signed out, it's a plain form (`GuestBoardForm`) that starts the board
//! as this browser's guest (`/api/auth/guest/board`), with a note that
//! it's kept on this device until you sign in.

use dioxus::prelude::*;

use models::board::{MAX_NAME, validate_name};
use crate::{
    Route,
    components::{ErrorLine, GuestNote, PostForm, VerifyEmailNote, use_mutation},
    shell::{use_me, use_my_boards},
};

#[component]
pub fn NewBoard() -> Element {
    // Unconfirmed: the server would turn the board down, so say why
    // before the form.
    let me = use_me();
    let signed_in = me.is_some();
    let unconfirmed = me.filter(|user| !user.email_verified).map(|user| user.email);

    rsx! {
        document::Title { "New board · SandHouse" }
        main { class: "compose-page look-glass",
            h1 { "New board" }
            p { class: "compose-intro", "A board is a place to collaborate: take notes, assign tasks, and more." }
            match (signed_in, unconfirmed) {
                (false, _) => rsx! {
                    GuestBoardForm {}
                    GuestNote {}
                },
                (true, Some(email)) => rsx! { div { class: "card compose", VerifyEmailNote { email } } },
                (true, None) => rsx! { BoardForm {} },
            }
            Link { class: "button button-ghost compose-back", to: Route::Boards {}, "Back to your boards" }
        }
    }
}

#[component]
fn BoardForm() -> Element {
    let mut name = use_signal(String::new);
    let my_boards = use_my_boards();
    let create = use_mutation();
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if create.busy() {
            return;
        }
        let name = name.read().trim().to_owned();
        if let Err(err) = validate_name(&name) {
            create.fail(err);
            return;
        }

        create.clear();
        create.run(api::boards::create_board(name), move |id| {
            my_boards.refresh();
            navigator().push(Route::BoardPage { id });
        });
    };

    rsx! {
        form { class: "card form compose", onsubmit: submit,
            label { r#for: "board-name", "Name" }
            input {
                id: "board-name",
                name: "name",
                placeholder: "Co-op puzzle game",
                maxlength: "{MAX_NAME}",
                required: true,
                autofocus: true,
                value: "{name}",
                oninput: move |evt| name.set(evt.value()),
            }

            ErrorLine { error: create.error() }
            button {
                class: "button button-primary compose-submit",
                r#type: "submit",
                disabled: !hydrated() || create.busy(),
                if create.busy() { "Creating…" } else { "Create board" }
            }
        }
    }
}

/// `BoardForm` for someone who isn't signed in: a plain form, so it works
/// before the wasm loads and in the apps (`PostForm`). The server starts
/// the board as this browser's guest and opens it.
#[component]
fn GuestBoardForm() -> Element {
    rsx! {
        PostForm { action: "/api/auth/guest/board", class: "card form compose",
            label { r#for: "board-name", "Name" }
            input {
                id: "board-name",
                name: "name",
                placeholder: "Co-op puzzle game",
                maxlength: "{MAX_NAME}",
                required: true,
                autofocus: true,
            }
            button { class: "button button-primary compose-submit", r#type: "submit", "Create board" }
        }
    }
}
