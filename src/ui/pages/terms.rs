//! The terms of service (`/terms`), linked from the footer and the sign-up
//! page. The text is `terms.md`, beside this file; keep it in step with what
//! the site does (blocking, reports, suspensions, boards, voice calls).

use dioxus::prelude::*;

use crate::ui::{
    Route, address,
    components::{Footer, Markdown, PageMeta, TopBar},
};

const TERMS: &str = include_str!("terms.md");

#[component]
pub fn Terms() -> Element {
    rsx! {
        PageMeta {
            title: "Terms of service · SandHouse",
            description: "The terms for using SandHouse: what you can expect from us, and what we expect from you.",
            path: address(&Route::Terms {}),
        }
        TopBar {}
        main { class: "legal-page",
            Markdown { source: TERMS }
        }
        Footer {}
    }
}
