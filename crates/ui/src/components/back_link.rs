//! The link under every back arrow (`BackButton`, `ScreenBar`, a
//! conversation's header): `history::back_or` once the wasm has loaded, a
//! plain link to `fallback` before that. Never a bare `Link` or `push` for
//! a way back: that adds a page instead of leaving one, and Back from where
//! it lands comes here again.

use dioxus::prelude::*;

use crate::{Route, history};

/// `fallback` is where it goes when Back would leave the app (a page
/// opened from a link).
#[component]
pub fn BackLink(
    fallback: Route,
    class: &'static str,
    #[props(default = "Back")] label: &'static str,
    children: Element,
) -> Element {
    let to = fallback.clone();
    rsx! {
        Link {
            class,
            to: fallback,
            title: label,
            "aria-label": label,
            onclick_only: true,
            onclick: move |_| {
                spawn(history::back_or(to.clone()));
            },
            {children}
        }
    }
}
