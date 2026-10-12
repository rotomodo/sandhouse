use dioxus::prelude::*;

use crate::ui::{Route, pages::FeedQuery};

/// The feed's search field. Lives in the top bar on narrow screens and in the
/// feed's side panel on wide ones.
#[component]
pub fn SearchBox(query: FeedQuery) -> Element {
    let mut text = use_signal(|| query.text.clone());

    rsx! {
        // A plain GET form: works before the wasm loads. Once it has, submit
        // goes through the router instead of reloading the page.
        form {
            class: "search",
            role: "search",
            method: "get",
            action: "/discover",
            onsubmit: move |evt| {
                evt.prevent_default();
                navigator().push(Route::Feed {
                    query: FeedQuery { text: text(), ..query.clone() },
                });
            },
            input {
                r#type: "search",
                name: "q",
                placeholder: "Search ambitions, skills, places…",
                "aria-label": "Search posts",
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
            }
            if let Some(kind) = query.kind {
                input { r#type: "hidden", name: "kind", value: kind.slug() }
            }
        }
    }
}
