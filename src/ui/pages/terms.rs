//! The terms of service (`/terms`), linked from the footer and the sign-up
//! page. The text is `terms.md`, beside this file; keep it in step with what
//! the site does (blocking, reports, suspensions, boards, voice calls).

use dioxus::prelude::*;

use crate::ui::components::{Footer, Markdown, TopBar};

const TERMS: &str = include_str!("terms.md");

#[component]
pub fn Terms() -> Element {
    rsx! {
        document::Title { "Terms of service · SandHouse" }
        TopBar {}
        main { class: "legal-page",
            Markdown { source: TERMS }
        }
        Footer {}
    }
}
