//! The General tab: the board's name and description, and whether it has
//! meetings.

use dioxus::prelude::*;

use super::{
    capitalized,
    toggle::{SaveFuture, SettingToggle},
    use_settings,
};
use models::board::{MAX_DESCRIPTION, MAX_NAME, validate_description, validate_name};
use crate::{
    components::{ErrorLine, FormStatus, SaveButton},
    error_text,
    pages::board::use_board,
    shell::use_my_boards,
};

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
    let mut status = use_signal(|| FormStatus::Idle);

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let (new_name, new_description) = (name.peek().trim().to_owned(), description.peek().trim().to_owned());
        if let Err(err) = validate_name(&new_name).and_then(|()| validate_description(&new_description)) {
            status.set(FormStatus::Failed(capitalized(&err.0)));
            return;
        }
        let call = async move {
            api::boards::update_board_profile(board, new_name.clone(), new_description.clone())
                .await
                .map_err(|err| capitalized(&error_text(&err)))?;
            let mut shared_board = ctx.board;
            {
                let mut board = shared_board.write();
                board.name = new_name;
                board.description = new_description;
            }
            my_boards.refresh();
            shared.reload();
            Ok::<_, String>(())
        };
        FormStatus::run(status, call, |()| "Saved.");
    };
    let dirty = {
        let saved = ctx.board.read();
        name.read().trim() != saved.name || description.read().trim() != saved.description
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
                    SaveButton { busy: status() == FormStatus::Saving, dirty, small: true }
                }
            }
            ErrorLine { error: status().error() }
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
    let save = use_callback(move |on: bool| {
        Box::pin(async move {
            api::boards::set_show_meetings(board, on).await?;
            let mut shared = ctx.board;
            shared.write().show_meetings = on;
            Ok::<_, HttpError>(())
        }) as SaveFuture
    });

    rsx! {
        section { class: "card settings-section",
            h2 { "Meetings" }
            SettingToggle {
                checked: settings.settings.peek().show_meetings,
                call: save,
                on_msg: "Meetings are on.",
                off_msg: "Meetings are off.",
                strong { "Turn on meetings" }
                " Adds Meetings to the side panel, where members schedule them, and the next few to the overview."
            }
        }
    }
}
