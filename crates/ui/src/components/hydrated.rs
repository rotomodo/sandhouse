//! Whether a component is on the page yet: false for its first render,
//! true once it's mounted.
//!
//! On the website that first render has to match the server's, which it
//! hydrates: a part streamed in later (a pane under a `SuspenseBoundary`)
//! is matched to the server's HTML only when its chunk comes, and Dioxus
//! loses track of its nodes if the part renders something else before
//! that (what it then removes stays on the page, and every change after
//! fails: links stop working). So anything only the browser has (what's
//! kept on this device, a button that needs the wasm) waits for this.
//! Effects run only once their component is mounted, which makes one the
//! signal.

use dioxus::prelude::*;

/// See the module. Read during render, it re-renders when it turns true.
pub fn use_hydrated() -> Signal<bool> {
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    hydrated
}
