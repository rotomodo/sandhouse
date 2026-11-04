//! Getting help (`/support`): a few words and the contact form, which
//! emails support (`api::contact`). The App Store's support URL points
//! here. Laid out like About: the simple top bar, a readable column.

use dioxus::prelude::*;

use models::contact::SUPPORT_EMAIL;
use crate::{
    Route, address,
    components::{ContactForm, Footer, PageMeta, TopBar, WebsiteLink},
};

#[component]
pub fn Support() -> Element {
    rsx! {
        PageMeta {
            title: "Support · SandHouse",
            description: "Get help with SandHouse: send us a question, an idea or a bug report.",
            path: address(&Route::Support {}),
        }
        TopBar {}
        main { class: "legal-page support-page",
            div { class: "markdown",
                h1 { "Support" }
                p {
                    "A question, an idea, or something broken? Write to us below and we'll reply by email. "
                    "You can also email "
                    a { href: "mailto:{SUPPORT_EMAIL}", "{SUPPORT_EMAIL}" }
                    ", or look through the "
                    WebsiteLink { to: Route::Docs {}, "help centre" }
                    "."
                }
            }
            ContactForm { ids: "support", dialog: None }
        }
        Footer {}
    }
}
