use dioxus::prelude::*;

use super::icon::{self, Icon};
use crate::ui::{
    Route,
    pages::{FeedQuery, FeedView},
};

/// Discover's search field, in the bar under the top bar: searches posts or
/// people, whichever is showing, keeping the kind.
#[component]
pub fn SearchBox(query: FeedQuery) -> Element {
    let mut text = use_signal(|| query.text.clone());
    let people = query.view == FeedView::People;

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
            Icon { paths: icon::SEARCH, size: 16 }
            input {
                r#type: "search",
                name: "q",
                placeholder: if people { "Search people by name, skills, interests…" } else { "Search ambitions, skills, places…" },
                "aria-label": if people { "Search people" } else { "Search posts" },
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
            }
            if people {
                input { r#type: "hidden", name: "view", value: "people" }
            }
            if let Some(kind) = query.kind {
                input { r#type: "hidden", name: "kind", value: kind.slug() }
            }
        }
    }
}
