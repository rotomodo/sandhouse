//! A back arrow for pages you usually reach from somewhere else: a post
//! from the feed, a board from a post. It goes Back, so the page you came
//! from comes back as you left it (the feed keeps your place; see
//! `pages::feed`), or to `fallback` when Back would leave the site, like on
//! a page opened from a shared link (`BackLink`).

use dioxus::prelude::*;

use crate::{
    Route,
    components::{
        BackLink,
        icon::{self, Icon},
    },
};

#[component]
pub fn BackButton(fallback: Route) -> Element {
    rsx! {
        BackLink { class: "back-button", fallback,
            span { class: "back-button-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            "Back"
        }
    }
}
