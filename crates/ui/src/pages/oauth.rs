//! `/oauth/consent/<id>`: where an app connecting over OAuth (an AI
//! assistant like Claude, usually) asks to work in your boards, and you
//! pick what it may do. `backend::oauth::authorize` sends you here; the form
//! is a plain one posting to `/api/oauth/consent`, whose redirect takes you
//! back to the app, so it works before the wasm loads too.
//!
//! An app's name is whatever it registered under, so the page shows where
//! it sends you back beside it, and warns when that's this computer.

use dioxus::prelude::*;
use uuid::Uuid;

use models::{board::BoardSummary, oauth::ConsentRequest, token::TokenAccess};
use crate::{
    Route,
    cache::use_reloaded,
    components::{Brand, LoadingInline},
    error_text,
};

#[component]
pub fn OAuthConsent(id: Uuid) -> Element {
    // Loaded with the server's render, so the page and its plain form work
    // before the wasm does.
    let loaded = use_reloaded(use_reactive!(|id| async move {
        let request = api::oauth::consent_request(id).await.map_err(|err| error_text(&err))?;
        let boards: Vec<BoardSummary> = match api::boards::my_boards().await {
            Ok(Some(mine)) => mine.boards.into_iter().filter(|board| board.membership.is_member()).collect(),
            _ => Vec::new(),
        };
        Ok::<_, String>((request, boards))
    }))?;

    rsx! {
        document::Title { "Connect an app · SandHouse" }
        main { class: "auth oauth-consent",
            Brand {}
            match loaded.and_then(|loaded| loaded.read().clone()).as_ref() {
                None => rsx! { p { class: "form-hint", LoadingInline {} } },
                Some(Err(err)) => rsx! {
                    h1 { class: "auth-title", "Couldn't connect the app" }
                    p { class: "form-error", role: "alert", "{err}" }
                    p { class: "auth-switch",
                        Link { to: Route::sign_in(), "Sign in" }
                        " and start again from the app."
                    }
                },
                Some(Ok((request, boards))) => rsx! {
                    ConsentForm { request: request.clone(), boards: boards.clone() }
                },
            }
        }
    }
}

#[component]
fn ConsentForm(request: ConsentRequest, boards: Vec<BoardSummary>) -> Element {
    let start = if request.wants_write { TokenAccess::Write } else { TokenAccess::Read };

    rsx! {
        h1 { class: "auth-title", "Let {request.client_name} use SandHouse?" }
        div { class: "oauth-app",
            p {
                "It will act as you: reading, and if you allow it, writing pages, work items, flash cards and spaces. "
                "It can only do what your role on each board allows, and only on boards whose settings have MCP turned on."
            }
            p { class: "oauth-redirect",
                "After you answer, you go back to "
                strong { "{request.redirect_host}" }
                "."
            }
            if request.redirect_is_local {
                p { class: "oauth-warning", role: "note",
                    "That's a program on this computer. Any app can call itself “{request.client_name}”, so only continue if you just started connecting it yourself."
                }
            } else {
                p { class: "form-hint",
                    "Any app can call itself “{request.client_name}”. Continue only if you just started connecting it and that address is the app you expect."
                }
            }
        }
        form { class: "form oauth-form", method: "post", action: "/api/oauth/consent",
            input { r#type: "hidden", name: "request", value: "{request.id}" }
            fieldset { class: "token-fieldset",
                legend { "What it can do" }
                for option in TokenAccess::ALL {
                    label { key: "{option.slug()}", class: "settings-check",
                        input { r#type: "radio", name: "access", value: option.slug(), checked: option == start }
                        span { strong { "{option.label()}" } " {option.description()}" }
                    }
                }
            }
            fieldset { class: "token-fieldset",
                legend { "Boards" }
                label { class: "settings-check",
                    input { r#type: "radio", name: "boards", value: "all", checked: true }
                    span { strong { "All your boards" } " Including ones you join later." }
                }
                label { class: "settings-check",
                    input { r#type: "radio", name: "boards", value: "some" }
                    span { strong { "Only these:" } }
                }
                // Always shown, so it works without the wasm; the server
                // ignores them unless "Only these" is picked.
                div { class: "token-boards",
                    if boards.is_empty() {
                        p { class: "form-hint", "You aren't on any boards yet." }
                    }
                    for board in boards {
                        label { key: "{board.id}", class: "settings-check",
                            input { r#type: "checkbox", name: "board", value: "{board.id}" }
                            span { "{board.name}" }
                        }
                    }
                }
            }
            div { class: "oauth-actions",
                button { class: "button button-primary", r#type: "submit", name: "decision", value: "approve", "Allow" }
                button { class: "button button-ghost", r#type: "submit", name: "decision", value: "deny", "Don't allow" }
            }
            p { class: "form-hint",
                "You can disconnect it any time from "
                Link { to: Route::AccessTokens {}, "Account → Access tokens" }
                "."
            }
        }
    }
}
