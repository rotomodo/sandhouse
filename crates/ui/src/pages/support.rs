//! Getting help (`/support`): the avatar menu's Help, and the footer's on
//! phones. Where to look (the help centre, About, the policies) and the
//! contact form, which emails support (`api::contact`). The App Store's
//! support URL points here. Laid out like About: the simple top bar, a
//! readable column.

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
            title: "Help · SandHouse",
            description: "Get help with SandHouse: send us a question, an idea or a bug report.",
            path: address(&Route::Support {}),
        }
        TopBar {}
        main { class: "legal-page support-page",
            div { class: "markdown",
                h1 { "Help" }
                ul { class: "support-links",
                    li { WebsiteLink { to: Route::Docs {}, "Help centre" } }
                    li { WebsiteLink { to: Route::About {}, "About SandHouse" } }
                    li { Link { to: Route::Terms {}, "Terms" } }
                    li { Link { to: Route::Privacy {}, "Privacy" } }
                }
                h2 { "Contact us" }
                p {
                    "A question, an idea, or something broken? Write to us below and we'll reply by email, "
                    "or email "
                    a { href: "mailto:{SUPPORT_EMAIL}", "{SUPPORT_EMAIL}" }
                    "."
                }
            }
            ContactForm { ids: "support", dialog: None }
        }
        Footer {}
    }
}
