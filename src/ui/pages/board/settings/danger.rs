//! The Delete tab, the owner's only: deleting the board for good, with
//! everything in it, once they've typed its name.

use dioxus::prelude::*;

use super::capitalized;
use crate::{
    api,
    models::board::Membership,
    ui::{
        Route,
        components::icon::{self, Icon},
        error_text,
        pages::{FeedQuery, board::use_board},
        shell::use_my_boards,
    },
};

#[component]
pub(super) fn Danger() -> Element {
    let ctx = use_board();
    let my_boards = use_my_boards();
    let board = ctx.id();
    let name = ctx.board.read().name.clone();
    let mut typed = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let matches = typed().trim() == name;

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let confirm = typed.peek().clone();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match api::boards::delete_board(board, confirm).await {
                Ok(()) => {
                    my_boards.refresh();
                    navigator().push(Route::Feed { query: FeedQuery::default() });
                }
                Err(err) => {
                    error.set(Some(capitalized(&error_text(&err))));
                    busy.set(false);
                }
            }
        });
    };

    if ctx.board.read().membership != Membership::Owner {
        return rsx! {
            section { class: "card settings-section",
                p { class: "settings-hint", "Only the board's owner can delete it." }
            }
        };
    }

    rsx! {
        section { class: "card settings-section bs-danger",
            h2 {
                Icon { paths: icon::ALERT, size: 16 }
                " Delete this board"
            }
            p { class: "settings-hint",
                "Deletes its channels and messages, spaces, pages, work items, decks and meetings for good, for everyone. Posts about it stay up, without the board. This can't be undone."
            }
            form { class: "form bs-form", onsubmit: submit, novalidate: true,
                label { r#for: "delete-confirm", "Type the board's name to confirm: " strong { "{name}" } }
                input {
                    id: "delete-confirm",
                    r#type: "text",
                    autocomplete: "off",
                    value: "{typed}",
                    oninput: move |event| typed.set(event.value()),
                }
                if let Some(err) = error() {
                    p { class: "form-error", role: "alert", "{err}" }
                }
                div { class: "bs-editor-actions",
                    button { class: "button button-danger button-small", r#type: "submit", disabled: busy() || !matches,
                        if busy() { "Deleting…" } else { "Delete the board" }
                    }
                }
            }
        }
    }
}
