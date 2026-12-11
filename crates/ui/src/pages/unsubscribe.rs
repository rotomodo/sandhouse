//! `/unsubscribe`: where the link in the emails about unopened notices goes
//! (`backend::inbox_emails`). A button, not unsubscribing on opening, since
//! mail scanners open links. A plain form posting to
//! `/api/email/unsubscribe`, so it works before the wasm loads; that sends
//! back here with `done` or `error`.

use dioxus::prelude::*;

use super::signin::AuthLayout;
use crate::{
    Route,
    components::{Brand, PostForm},
};

#[component]
pub fn Unsubscribe(token: String, done: String, error: String) -> Element {
    rsx! {
        document::Title { "Unsubscribe · SandHouse" }
        AuthLayout {
            Brand {}
            h1 { class: "auth-title", "Unsubscribe" }
            if !done.is_empty() {
                p { class: "form-saved", role: "status", "You won't get emails about unopened notifications." }
                p { class: "auth-lead",
                    "Changed your mind? Turn them back on in "
                    Link { to: Route::Preferences {}, "Preferences" }
                    "."
                }
            } else if !error.is_empty() || token.is_empty() {
                p { class: "form-error", role: "alert",
                    "This link doesn't work. Turn the emails off in "
                    Link { to: Route::Preferences {}, "Preferences" }
                    " instead."
                }
            } else {
                p { class: "auth-lead", "Stop emails about notifications you haven't opened?" }
                PostForm { class: "form", action: "/api/email/unsubscribe",
                    input { r#type: "hidden", name: "token", value: "{token}" }
                    button { class: "button button-primary auth-submit", r#type: "submit", "Unsubscribe" }
                }
            }
        }
    }
}
