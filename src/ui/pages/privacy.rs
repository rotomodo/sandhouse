//! The privacy policy (`/privacy`), linked from the footer. The text is
//! `privacy.md`, beside this file; keep it in step with what the code
//! collects and keeps (the events table's retention, say).

use dioxus::prelude::*;

use crate::ui::{
    Route, address,
    components::{Footer, Markdown, PageMeta, TopBar},
};

const POLICY: &str = include_str!("privacy.md");

#[component]
pub fn Privacy() -> Element {
    rsx! {
        PageMeta {
            title: "Privacy policy · SandHouse",
            description: "What SandHouse collects when you use it, who can see it, and how long it's kept.",
            path: address(&Route::Privacy {}),
        }
        TopBar {}
        main { class: "legal-page",
            Markdown { source: POLICY }
        }
        Footer {}
    }
}
