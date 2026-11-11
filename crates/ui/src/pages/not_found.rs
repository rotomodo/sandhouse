use dioxus::prelude::*;

use crate::{Route, components::Missing};

#[component]
pub fn NotFound(segments: Vec<String>) -> Element {
    let path = segments.join("/");
    rsx! {
        Missing { title: "Not found · SandHouse" }
        main { class: "not-found look-glass",
            h1 { "Nothing here yet." }
            p { class: "feed-note", "/{path} doesn't exist (yet)." }
            Link { class: "button button-primary", to: Route::discover(), "Back to the feed" }
        }
    }
}
