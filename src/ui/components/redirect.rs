//! Sends you to another page in place of this one, like a signed-out visit
//! to a page that needs an account. It swaps the route rather than pushing,
//! so Back skips the page that redirected.
//!
//! It happens once the wasm runs: effects don't run while the server
//! renders, so a page loaded straight from the server shows `children`
//! until then. When that matters, redirect on the server instead (see
//! `server::routes::home`).

use dioxus::prelude::*;

use crate::ui::{Route, shell::use_me};

#[component]
pub fn Redirect(to: Route, children: Element) -> Element {
    use_effect(move || {
        navigator().replace(to.clone());
    });
    children
}

/// `children` for someone signed in; anyone else is sent to sign in. Who's
/// signed in is the shell's (`shell::use_me`), so it never waits on the
/// server.
#[component]
pub fn RequireSignIn(children: Element) -> Element {
    if use_me().is_some() {
        children
    } else {
        rsx! { Redirect { to: Route::SignIn { error: String::new() } } }
    }
}
