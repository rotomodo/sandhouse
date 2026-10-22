//! The Access tab: who can see the board from outside (`Visibility`), and
//! how people get on it (`JoinPolicy`). A private board takes invites
//! only, whatever the join setting says.

use dioxus::prelude::*;

use super::{Notice, capitalized, use_settings};
use crate::{
    api,
    models::board::{JoinPolicy, Visibility},
    ui::{error_text, pages::board::use_board, shell::use_my_boards},
};

#[component]
pub(super) fn Access() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let my_boards = use_my_boards();
    let board = ctx.id();
    let mut visibility = use_signal(|| shared.settings.peek().visibility);
    let mut policy = use_signal(|| shared.settings.peek().join_policy);
    let mut error = use_signal(|| None::<String>);
    let mut saved = use_signal(|| None::<String>);

    let mut save = move |next_visibility: Visibility, next_policy: JoinPolicy| {
        let before = (*visibility.peek(), *policy.peek());
        visibility.set(next_visibility);
        policy.set(next_policy);
        error.set(None);
        saved.set(None);
        spawn(async move {
            match api::boards::set_board_access(board, next_visibility, next_policy).await {
                Ok(()) => {
                    let mut shared_board = ctx.board;
                    {
                        let mut board = shared_board.write();
                        board.visibility = next_visibility;
                        board.join_policy = next_policy;
                    }
                    my_boards.refresh();
                    shared.reload();
                    saved.set(Some("Saved.".into()));
                }
                Err(err) => {
                    visibility.set(before.0);
                    policy.set(before.1);
                    error.set(Some(capitalized(&error_text(&err))));
                }
            }
        });
    };

    let private = visibility() == Visibility::Private;
    rsx! {
        section { class: "card settings-section",
            h2 { "Who can see it" }
            div { class: "bs-options", role: "radiogroup", "aria-label": "Who can see the board",
                for option in Visibility::ALL {
                    label { key: "{option.slug()}", class: if visibility() == option { "bs-option bs-on" } else { "bs-option" },
                        input {
                            r#type: "radio",
                            name: "board-visibility",
                            checked: visibility() == option,
                            onchange: move |_| {
                                let current = *policy.peek();
                                save(option, current);
                            },
                        }
                        span {
                            strong { "{option.label()}" }
                            span { class: "bs-option-text", "{option.description()}" }
                        }
                    }
                }
            }
        }
        section { class: "card settings-section",
            h2 { "How people join" }
            if private {
                p { class: "settings-hint", "A private board takes invites only. Make it public to let people ask to join, or join by themselves." }
            }
            div { class: "bs-options", role: "radiogroup", "aria-label": "How people join",
                for option in JoinPolicy::ALL {
                    label {
                        key: "{option.slug()}",
                        class: match (policy() == option, private) {
                            (_, true) => "bs-option bs-off",
                            (true, false) => "bs-option bs-on",
                            (false, false) => "bs-option",
                        },
                        input {
                            r#type: "radio",
                            name: "board-join",
                            checked: policy() == option,
                            disabled: private,
                            onchange: move |_| {
                                let current = *visibility.peek();
                                save(current, option);
                            },
                        }
                        span {
                            strong { "{option.label()}" }
                            span { class: "bs-option-text", "{option.description()}" }
                        }
                    }
                }
            }
            Notice { saved, error }
        }
    }
}
