//! A back arrow for pages you usually reach from somewhere else: a post
//! from the feed, a board from a post. It goes Back, so the page you came
//! from comes back as you left it (the feed keeps your place; see
//! `pages::feed`), or to `fallback` when Back would leave the site, like on
//! a page opened from a shared link. Before the wasm loads, it's a plain
//! link to `fallback`.

use dioxus::prelude::*;

use crate::ui::{
    Route,
    components::icon::{self, Icon},
    history,
};

#[component]
pub fn BackButton(fallback: Route) -> Element {
    let to = fallback.clone();
    rsx! {
        Link {
            class: "back-button",
            to: fallback,
            onclick_only: true,
            onclick: move |_| {
                let to = to.clone();
                spawn(async move {
                    if history::can_go_back().await {
                        navigator().go_back();
                    } else {
                        navigator().push(to);
                    }
                });
            },
            span { class: "back-button-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            "Back"
        }
    }
}
