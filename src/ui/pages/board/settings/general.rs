//! The General tab: the board's name and description, and what its
//! overview shows.

use dioxus::prelude::*;

use super::{Notice, capitalized, use_settings};
use crate::{
    api,
    models::board::{MAX_DESCRIPTION, MAX_NAME, validate_description, validate_name},
    ui::{error_text, pages::board::use_board, shell::use_my_boards},
};

#[component]
pub(super) fn General() -> Element {
    rsx! {
        Profile {}
        Overview {}
    }
}

/// Name and description.
#[component]
fn Profile() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let my_boards = use_my_boards();
    let board = ctx.id();
    let mut name = use_signal(|| shared.settings.peek().name.clone());
    let mut description = use_signal(|| shared.settings.peek().description.clone());
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let (new_name, new_description) = (name.peek().trim().to_owned(), description.peek().trim().to_owned());
        if let Err(err) = validate_name(&new_name).and_then(|()| validate_description(&new_description)) {
            error.set(Some(capitalized(&err)));
            return;
        }
        busy.set(true);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::update_board_profile(board, new_name.clone(), new_description.clone()).await {
                Ok(()) => {
                    let mut shared_board = ctx.board;
                    {
                        let mut board = shared_board.write();
                        board.name = new_name;
                        board.description = new_description;
                    }
                    my_boards.refresh();
                    shared.reload();
                    saved.set(Some("Saved.".into()));
                }
                Err(err) => error.set(Some(capitalized(&error_text(&err)))),
            }
            busy.set(false);
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "Board" }
            form { class: "form bs-form", onsubmit: submit, novalidate: true,
                label { r#for: "board-name", "Name" }
                input {
                    id: "board-name",
                    r#type: "text",
                    maxlength: MAX_NAME as i64,
                    autocomplete: "off",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                label { r#for: "board-description", "Description" }
                textarea {
                    id: "board-description",
                    rows: 3,
                    maxlength: MAX_DESCRIPTION as i64,
                    placeholder: "What the board is for, in a line or two. It shows on the overview and when you post about it.",
                    value: "{description}",
                    oninput: move |event| description.set(event.value()),
                }
                div { class: "bs-editor-actions",
                    button { class: "button button-primary button-small", r#type: "submit", disabled: busy(), "Save" }
                }
            }
            Notice { saved, error }
        }
    }
}

/// What the overview shows.
#[component]
fn Overview() -> Element {
    let ctx = use_board();
    let settings = use_settings();
    let board = ctx.id();
    let mut show_meetings = use_signal(|| settings.settings.peek().show_meetings);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let toggle_meetings = move |event: FormEvent| {
        let show = event.checked();
        show_meetings.set(show);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_show_meetings(board, show).await {
                Ok(()) => {
                    let mut shared = ctx.board;
                    shared.write().show_meetings = show;
                    saved.set(Some(if show { "The overview shows upcoming meetings." } else { "Upcoming meetings are off the overview." }.into()));
                }
                Err(err) => {
                    show_meetings.set(!show);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "Overview" }
            p { class: "settings-hint", "What members see first when they open the board." }
            label { class: "settings-check",
                input { r#type: "checkbox", checked: show_meetings(), onchange: toggle_meetings }
                span {
                    strong { "Show upcoming meetings" }
                    " A \"Coming up\" card with the next few meetings. Meetings are always in the side panel."
                }
            }
            Notice { saved, error }
        }
    }
}
