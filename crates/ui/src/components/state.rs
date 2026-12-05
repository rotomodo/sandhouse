//! What a page shows instead of its content: while it loads, when it
//! couldn't, when there's nothing yet, and when what it's for isn't there.
//! Pages still load with `use_server_future` themselves (how they suspend
//! and reload differs); these are the arms of the `match` on it, and
//! `LoadingBoundary` is where the page waits for it.

use dioxus::prelude::*;
use uuid::Uuid;

use super::avatar::{INSECTS, WALKERS};
use super::icon::Icon;
use crate::{Route, error_text};

/// "Loading…", for a page or a panel: one of the avatar insects walking
/// in place on sand that slides past underneath. It fades in after a
/// moment, so a quick load shows nothing.
#[component]
pub fn Loading(
    /// The insect's width and height, in px; the sand is wider.
    #[props(default = 56)]
    size: u32,
) -> Element {
    rsx! {
        div { class: "loading", role: "status",
            WalkingOnSand { size }
            p { "Loading…" }
        }
    }
}

/// `Loading`'s picture alone: an insect walking in place on sliding sand,
/// for a wait that says what it's waiting for itself (an update).
#[component]
pub fn WalkingOnSand(
    /// The insect's width and height, in px; the sand is wider.
    #[props(default = 56)]
    size: u32,
) -> Element {
    rsx! {
        span { class: "loading-sand", style: "--size: {size}px", WalkingInsect { size } }
    }
}

/// "Loading…" in a line of text: a hint, a menu row. A small insect walks
/// beside it.
#[component]
pub fn LoadingInline() -> Element {
    rsx! {
        span { class: "loading-inline", role: "status", WalkingInsect { size: 20 } "Loading…" }
    }
}

/// Where part of a page waits for its data: `Loading` in its place until
/// what's inside has loaded, while the rest of the page (the top bar, the
/// heading, the search) and the app around it stay up. Put it around the
/// component that calls `use_server_future(..)?`, below the page's own
/// chrome: a wait with no boundary under it goes up to the root's, which
/// blanks the whole window.
///
/// Swapping a keyed component that's waiting inside one loses track of the
/// old one's nodes (see `BoardLoader`): put the boundary inside what's
/// keyed, not around it. And a loader that loads again while it's on
/// screen waits here only the first time (`cache::use_reloaded`).
#[component]
pub fn LoadingBoundary(children: Element) -> Element {
    rsx! {
        SuspenseBoundary { fallback: |_| rsx! { Loading {} }, {children} }
    }
}

/// One of the avatar insects walking in place (the ones drawn without legs
/// flap), a different one each time; standing still for those who'd rather
/// nothing moved.
#[component]
fn WalkingInsect(size: u32) -> Element {
    // Picked in an effect, which only runs on the client: the server's page
    // and the client's first render, which hydrates it, both have none yet.
    let mut insect = use_signal(|| None::<usize>);
    use_effect(move || insect.set(Some((Uuid::new_v4().as_u128() % WALKERS.len() as u128) as usize)));

    rsx! {
        span { class: "walking-insect", style: "width: {size}px; height: {size}px",
            if let Some(i) = insect() {
                picture {
                    source { "media": "(prefers-reduced-motion: reduce)", "srcset": "{INSECTS[i]}" }
                    img { src: "{WALKERS[i]}", alt: "", width: "{size}", height: "{size}" }
                }
            }
        }
    }
}

/// "Couldn't {what}: {err}", where the page would be: `what` is "load
/// your inbox", "open this page".
#[component]
pub fn LoadError(#[props(into)] what: String, #[props(into)] err: String) -> Element {
    rsx! { p { class: "feed-note feed-error", "Couldn't {what}: {err}" } }
}

/// Nothing here yet: an icon, a heading, a line (the children, if any:
/// none hides it) and maybe something to do about it. `wk-empty`, or `class` (whose icon is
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
            p { class: "empty-state-line", {children} }
            {action}
        }
    }
}

/// What a board's page shows when what it's for isn't there (deleted, or a
/// bad link): "This {noun} isn't here", `hint` for why (when there's more
/// to say than the title), and a way out
/// (`back`, "Back to the board" unless `back_label` says otherwise).
///
/// No `Missing` (a 404) here: inside a board, add one where it's wanted.
#[component]
pub fn NotHere(
    icon: &'static [&'static str],
    noun: &'static str,
    #[props(default, into)] hint: String,
    /// Where the button goes, and what it says.
    back: Route,
    #[props(default = "Back to the board")] back_label: &'static str,
) -> Element {
    rsx! {
        EmptyState { icon, title: format!("This {noun} isn't here"),
            action: rsx! { Link { class: "button button-ghost button-small", to: back, "{back_label}" } },
            if !hint.is_empty() {
                "{hint}"
            }
        }
    }
}

/// For a loader's `map_err`: whether the server said it isn't there (for
/// `NotHere`), and the message otherwise (for `LoadError`).
pub fn not_found(err: HttpError) -> (bool, String) {
    (err.status == StatusCode::NOT_FOUND, error_text(&err))
}
