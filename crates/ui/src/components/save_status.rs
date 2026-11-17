//! An editor's save status beside its title: "Saving…", "Saved", "Not
//! sent yet", or why a change couldn't be saved.

use dioxus::prelude::*;

use crate::device_docs::SaveLine;

/// `line` as a `span.{class}` (with `{class}-error` when a change couldn't
/// be saved); nothing when it says nothing.
#[component]
pub(crate) fn SaveStatusBadge(line: SaveLine, class: &'static str) -> Element {
    let text = line.text();
    if text.is_empty() {
        return rsx! {};
    }
    let class = if line.failed() { format!("{class} {class}-error") } else { class.to_owned() };
    rsx! {
        span { class, role: "status", "{text}" }
    }
}
