//! `/boards/new`: start a board. Just a name for now; "Create board" makes
//! it, with you as the owner, and opens it. The new-post page links here in
//! a new tab, and picks the board up when you come back (see
//! `new_post::BoardField`).
//!
//! Like the new-post page, this needs the wasm; the button stays disabled
//! until it has loaded. Until your email is confirmed it's a note saying so
//! instead (`components::VerifyEmailNote`); the shell's "Start a board"
//! buttons open the same note without coming here.

use dioxus::prelude::*;

use crate::{
    api,
    models::board::{MAX_NAME, validate_name},
    ui::{
        Route,
        components::{Redirect, VerifyEmailNote},
        error_text,
        shell::use_my_boards,
    },
};

#[component]
pub fn NewBoard() -> Element {
    let user = use_server_future(api::current_user)?;

    let body = match &*user.read() {
        None => rsx! { p { class: "feed-note", "Loading…" } },
        // The server would turn the board down; say why before the form.
        Some(Ok(Some(user))) if !user.email_verified => rsx! {
            div { class: "card compose", VerifyEmailNote { email: user.email.clone() } }
        },
        Some(Ok(Some(_))) => rsx! { BoardForm {} },
        Some(Ok(None)) => rsx! { Redirect { to: Route::SignIn { error: String::new() } } },
        Some(Err(err)) => rsx! { p { class: "feed-note feed-error", "Couldn't check who's signed in: {err}" } },
    };

    rsx! {
        document::Title { "New board · SandHouse" }
        main { class: "compose-page",
            h1 { "New board" }
            p { class: "compose-intro", "A board is a place to collaborate: take notes, assign tasks, and more." }
            {body}
            Link { class: "button button-ghost compose-back", to: Route::Boards {}, "Back to your boards" }
        }
    }
}

#[component]
fn BoardForm() -> Element {
    let mut name = use_signal(String::new);
    let my_boards = use_my_boards();
    let mut error = use_signal(|| None::<String>);
    let mut creating = use_signal(|| false);
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        if creating() {
            return;
        }
        let name = name.read().trim().to_owned();
        if let Err(err) = validate_name(&name) {
            error.set(Some(err));
            return;
        }

        error.set(None);
        creating.set(true);
        spawn(async move {
            match api::boards::create_board(name).await {
                Ok(id) => {
                    my_boards.refresh();
                    navigator().push(Route::BoardPage { id });
                }
                Err(err) => {
                    error.set(Some(error_text(&err)));
                    creating.set(false);
                }
            }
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

            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "{err}" }
            }
            button {
                class: "button button-primary compose-submit",
                r#type: "submit",
                disabled: !hydrated() || creating(),
                if creating() { "Creating…" } else { "Create board" }
            }
        }
    }
}
