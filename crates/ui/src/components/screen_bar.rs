//! Phones: the slim bar Messages and the inbox get instead of the top bar,
//! like the one over what's open in a board (`PaneHeader`): a way back to
//! wherever you came from (as swiping does, `ui::swipes`), the title, then
//! Messages and the inbox. Hidden on wide screens, where the top bar stays.
//! See screen_bar.css.

use dioxus::prelude::*;

use crate::{
    Route,
    components::{
        BackLink, InboxLinks,
        icon::{self, Icon},
    },
};

/// `fallback` is where back goes when Back would leave the app (a page
/// opened from a link).
#[component]
pub fn ScreenBar(title: &'static str, fallback: Route) -> Element {
    rsx! {
        header { class: "screenbar",
            BackLink { class: "screenbar-back", fallback,
                span { class: "screenbar-back-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            }
            h1 { class: "screenbar-title", "{title}" }
            div { class: "screenbar-icons", InboxLinks {} }
        }
    }
}
