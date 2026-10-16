//! Sends you to another page in place of this one, like a signed-out visit
//! to a page that needs an account. It swaps the route rather than pushing,
//! so Back skips the page that redirected.
//!
//! It happens once the wasm runs: effects don't run while the server
//! renders, so a page loaded straight from the server shows `children`
//! until then. When that matters, redirect on the server instead (see
//! `server::routes::home`).

use dioxus::prelude::*;

use crate::ui::Route;

#[component]
pub fn Redirect(to: Route, children: Element) -> Element {
    use_effect(move || {
        navigator().replace(to.clone());
    });
    children
}
