//! What a token or an app connected over OAuth may do, and on which
//! boards: the fieldsets of the token form (`pages::account::tokens`) and
//! the consent page (`pages::oauth`).

use dioxus::prelude::*;
use uuid::Uuid;

use models::{board::BoardSummary, token::TokenAccess};

/// The boards fieldset's choice: "All your boards" (`all`), or the ones
/// `picked` from `boards`.
#[derive(Clone, PartialEq)]
pub(crate) struct BoardsPick {
    /// The boards you're on.
    pub(crate) boards: Vec<BoardSummary>,
    pub(crate) all: Signal<bool>,
    pub(crate) picked: Signal<Vec<Uuid>>,
    /// Listed even while "All your boards" is on: a form that posts and
    /// works before the wasm loads (the server ignores them then).
    pub(crate) always_listed: bool,
}

/// "What it can do", then (with `boards`) "Boards". The fields are named
/// `access`, `boards` and `board`, for a form that posts them; they keep
/// `access` and `boards` up to date as well.
#[component]
pub(crate) fn AccessFields(access: Signal<TokenAccess>, boards: Option<BoardsPick>) -> Element {
    let mut access = access;
    rsx! {
        fieldset { class: "token-fieldset",
            legend { "What it can do" }
            for option in TokenAccess::ALL {
                label { key: "{option.slug()}", class: "settings-check",
                    input {
                        r#type: "radio",
                        name: "access",
                        value: option.slug(),
                        checked: access() == option,
                        onchange: move |_| access.set(option),
                    }
                    span { strong { "{option.label()}" } " {option.description()}" }
                }
            }
        }
        if let Some(pick) = boards {
            BoardsFieldset { pick }
        }
    }
}

#[component]
fn BoardsFieldset(pick: BoardsPick) -> Element {
    let BoardsPick { boards, mut all, mut picked, always_listed } = pick;
    let none = boards.is_empty();
    rsx! {
        fieldset { class: "token-fieldset",
            legend { "Boards" }
            label { class: "settings-check",
                input { r#type: "radio", name: "boards", value: "all", checked: all(), onchange: move |_| all.set(true) }
                span { strong { "All your boards" } " Including ones you join later." }
            }
            label { class: "settings-check",
                input { r#type: "radio", name: "boards", value: "some", checked: !all(), onchange: move |_| all.set(false) }
                span { strong { if always_listed { "Only these:" } else { "Only these" } } }
            }
            if always_listed || !all() {
                div { class: "token-boards",
                    if none {
                        p { class: "form-hint", "You aren't on any boards yet." }
                    }
                    for board in boards {
                        label { key: "{board.id}", class: "settings-check",
                            input {
                                r#type: "checkbox",
                                name: "board",
                                value: "{board.id}",
                                checked: picked.read().contains(&board.id),
                                onchange: move |event: FormEvent| {
                                    let mut picked = picked.write();
                                    picked.retain(|id| *id != board.id);
                                    if event.checked() {
                                        picked.push(board.id);
                                    }
                                },
                            }
                            span { "{board.name}" }
                        }
                    }
                }
            }
        }
    }
}
