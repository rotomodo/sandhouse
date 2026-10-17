//! The privacy policy (`/privacy`), linked from the footer. The text is
//! `privacy.md`, beside this file; keep it in step with what the code
//! collects and keeps (the events table's retention, say).

use dioxus::prelude::*;

use crate::ui::components::{Footer, Markdown, TopBar};

const POLICY: &str = include_str!("privacy.md");

#[component]
pub fn Privacy() -> Element {
    rsx! {
        document::Title { "Privacy policy · SandHouse" }
        TopBar {}
        main { class: "legal-page",
            Markdown { source: POLICY }
        }
        Footer {}
    }
}
