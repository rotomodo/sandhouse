//! How far along someone's match card is ("Incomplete · 2 of 5 answered"),
//! as a bar: on the Matches gate and the account's Profile section.

use dioxus::prelude::*;

use crate::models::matching::strength::{Level, Strength};

/// "Match card · 3 of 5", as a bar.
#[component]
pub fn StrengthBar(strength: Strength) -> Element {
    let answered = strength.answered();
    rsx! {
        div { class: "strength",
            div { class: "strength-label",
                span { class: "strength-level strength-level-{level_slug(strength.level)}", {strength.level.label()} }
                span { "{answered} of 5 answered" }
            }
            div { class: "strength-track", role: "progressbar",
                "aria-valuemin": "0",
                "aria-valuemax": "5",
                "aria-valuenow": "{answered}",
                "aria-label": "Match card, {answered} of 5 answered",
                div { class: "strength-fill", style: "width: {answered * 20}%" }
            }
        }
    }
}

fn level_slug(level: Level) -> &'static str {
    match level {
        Level::Incomplete => "incomplete",
        Level::Basic => "basic",
        Level::MatchReady => "ready",
        Level::AllStar => "allstar",
    }
}

