//! Who someone is where others see them working: their caret in a text
//! (`editor::shared_text`, drawn by js/src/shared/carets.js) and their
//! pointer on a diagram. Hovering either shows `PresenceCard`, their
//! avatar and username; the carets' card is the same markup, made in JS.
//! See presence.css.

use dioxus::prelude::*;
use uuid::Uuid;

use super::Avatar;

/// Someone working on the board, as others see them: whoever the editor's
/// for says (a board: `BoardCtx::person`).
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: Uuid,
    /// Their username ("Someone" without one: never their email).
    pub name: String,
    /// Their photo; `None` shows their insect.
    pub avatar_url: Option<String>,
    /// Their caret's and pointer's color.
    pub color: &'static str,
}

/// Their avatar and username, in their color.
#[component]
pub fn PresenceCard(person: Person) -> Element {
    rsx! {
        span { class: "presence-card", style: "--who: {person.color};",
            Avatar { user_id: person.id, url: person.avatar_url.clone(), size: 20 }
            span { class: "presence-name", "{person.name}" }
        }
    }
}
