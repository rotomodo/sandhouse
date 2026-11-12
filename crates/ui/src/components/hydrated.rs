//! Whether a component is on the page yet: false for its first render,
//! true once it's mounted. On the website, what needs the wasm (a submit
//! button: before it loads, submitting reloads the page) waits for this.
//! Effects run only once their component is mounted, which makes one the
//! signal.

use dioxus::prelude::*;

/// See the module. Read during render, it re-renders when it turns true.
pub fn use_hydrated() -> Signal<bool> {
    let mut hydrated = use_signal(|| false);
    use_effect(move || hydrated.set(true));
    hydrated
}
