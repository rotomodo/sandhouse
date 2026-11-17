//! The General tab: the board's name and description, and whether it has
//! meetings.

use dioxus::prelude::*;

use super::{Notice, capitalized, use_settings};
use models::board::{MAX_DESCRIPTION, MAX_NAME, validate_description, validate_name};
use crate::{components::use_mutation, error_text, pages::board::use_board, shell::use_my_boards};

#[component]
pub(super) fn General() -> Element {
    rsx! {
        Profile {}
        Meetings {}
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
    let saving = use_mutation();
    let mut saved = use_signal(|| None::<String>);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let (new_name, new_description) = (name.peek().trim().to_owned(), description.peek().trim().to_owned());
        if let Err(err) = validate_name(&new_name).and_then(|()| validate_description(&new_description)) {
            saving.fail(capitalized(&err.0));
            return;
        }
        saving.clear();
        saved.set(None);
        let call = api::boards::update_board_profile(board, new_name.clone(), new_description.clone());
        saving.run_with(
            call,
            move |()| {
                let mut shared_board = ctx.board;
                {
                    let mut board = shared_board.write();
                    board.name = new_name;
                    board.description = new_description;
                }
                my_boards.refresh();
                shared.reload();
                saved.set(Some("Saved.".into()));
            },
            |err| Some(capitalized(&error_text(&err))),
        );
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
                    placeholder: "What the board is for, in a line or two.",
                    value: "{description}",
                    oninput: move |event| description.set(event.value()),
                }
                div { class: "bs-editor-actions",
                    button { class: "button button-primary button-small", r#type: "submit", disabled: saving.busy(), "Save" }
                }
            }
            Notice { saved, error: saving.error }
        }
    }
}

/// Meetings, off for new boards. On, they get a link in the side panel
/// and the next few on the overview.
#[component]
fn Meetings() -> Element {
    let ctx = use_board();
    let settings = use_settings();
    let board = ctx.id();
    let mut meetings_on = use_signal(|| settings.settings.peek().show_meetings);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let toggle_meetings = move |event: FormEvent| {
        let on = event.checked();
        meetings_on.set(on);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_show_meetings(board, on).await {
                Ok(()) => {
                    let mut shared = ctx.board;
                    shared.write().show_meetings = on;
                    saved.set(Some(if on { "Meetings are on." } else { "Meetings are off." }.into()));
                }
                Err(err) => {
                    meetings_on.set(!on);
                    error.set(Some(format!("Couldn't change that: {}", error_text(&err))));
                }
            }
        });
    };

    rsx! {
        section { class: "card settings-section",
            h2 { "Meetings" }
            label { class: "settings-check",
                input { r#type: "checkbox", checked: meetings_on(), onchange: toggle_meetings }
                span {
                    strong { "Turn on meetings" }
                    " Adds Meetings to the side panel, where members schedule them, and the next few to the overview."
                }
            }
            Notice { saved, error }
        }
    }
}
