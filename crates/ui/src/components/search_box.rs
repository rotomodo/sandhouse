use dioxus::prelude::*;

use super::icon::{self, Icon};
use crate::{
    Route,
    pages::{FeedQuery, FeedView},
};

/// Discover's search field, in the bar under the top bar: searches posts,
/// people or boards, whichever is showing, keeping the kind.
#[component]
pub fn SearchBox(query: FeedQuery) -> Element {
    let mut text = use_signal(|| query.text.clone());
    let (placeholder, label, view) = match query.view {
        FeedView::Posts => ("Search ambitions, skills, places…", "Search posts", None),
        FeedView::People => ("Search people by name, skills, interests…", "Search people", Some("people")),
        FeedView::Boards => ("Search boards by name, topic, owner…", "Search boards", Some("boards")),
    };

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
                placeholder,
                "aria-label": label,
                value: "{text}",
                oninput: move |evt| text.set(evt.value()),
            }
            if let Some(view) = view {
                input { r#type: "hidden", name: "view", value: view }
            }
            if let Some(kind) = query.kind {
                input { r#type: "hidden", name: "kind", value: kind.slug() }
            }
        }
    }
}
