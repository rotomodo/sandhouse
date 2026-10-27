//! What a page shows instead of its content: while it loads, when it
//! couldn't, when there's nothing yet, and when what it's for isn't there.
//! Pages still load with `use_server_future` themselves (how they suspend
//! and reload differs); these are the arms of the `match` on it.

use dioxus::prelude::*;

use super::icon::Icon;
use crate::ui::{Route, error_text};

/// "Loading…", quietly.
#[component]
pub fn Loading() -> Element {
    rsx! { p { class: "feed-note", "Loading…" } }
}

/// "Couldn't {what}: {err}", where the page would be: `what` is "load
/// your inbox", "open this page".
#[component]
pub fn LoadError(#[props(into)] what: String, #[props(into)] err: String) -> Element {
    rsx! { p { class: "feed-note feed-error", "Couldn't {what}: {err}" } }
}

/// Nothing here yet: an icon, a heading, a line (the children) and maybe
/// something to do about it. `wk-empty`, or `class` (whose icon is
/// `{class}-icon`).
#[component]
pub fn EmptyState(
    icon: &'static [&'static str],
    #[props(into)] title: String,
    #[props(default = "wk-empty")] class: &'static str,
    #[props(default = 24)] icon_size: u32,
    /// After the line: a button or link.
    #[props(default)]
    action: Option<Element>,
    children: Element,
) -> Element {
    rsx! {
        div { class,
            span { class: "{class}-icon", Icon { paths: icon, size: icon_size } }
            h2 { "{title}" }
            p { {children} }
            {action}
        }
    }
}

/// What a board's page shows when what it's for isn't there (deleted, or a
/// bad link): "This {noun} isn't here", `hint` for why, and a way out
/// (`back`, "Back to the board" unless `back_label` says otherwise).
///
/// No `Missing` (a 404) here: inside a board, add one where it's wanted.
#[component]
pub fn NotHere(
    icon: &'static [&'static str],
    noun: &'static str,
    #[props(into)] hint: String,
    /// Where the button goes, and what it says.
    back: Route,
    #[props(default = "Back to the board")]
    back_label: &'static str,
) -> Element {
    rsx! {
        EmptyState { icon, title: format!("This {noun} isn't here"),
            action: rsx! { Link { class: "button button-ghost button-small", to: back, "{back_label}" } },
            "{hint}"
        }
    }
}

/// For a loader's `map_err`: whether the server said it isn't there (for
/// `NotHere`), and the message otherwise (for `LoadError`).
pub fn not_found(err: HttpError) -> (bool, String) {
    (err.status == StatusCode::NOT_FOUND, error_text(&err))
}
