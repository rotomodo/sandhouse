//! Phones: the slim bar Messages and the inbox get instead of the top bar,
//! like the one over what's open in a board (`PaneHeader`): a way back to
//! wherever you came from (as swiping does, `ui::swipes`), the title, then
//! Messages and the inbox. Hidden on wide screens, where the top bar stays.
//! See screen_bar.css.

use dioxus::prelude::*;

use crate::{
    Route,
    components::{
        InboxLinks,
        icon::{self, Icon},
    },
    history,
};

/// `fallback` is where back goes when Back would leave the app (a page
/// opened from a link).
#[component]
pub fn ScreenBar(title: &'static str, fallback: Route) -> Element {
    let to = fallback.clone();
    rsx! {
        header { class: "screenbar",
            Link {
                class: "screenbar-back",
                to: fallback,
                title: "Back",
                "aria-label": "Back",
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
                span { class: "screenbar-back-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            }
            h1 { class: "screenbar-title", "{title}" }
            div { class: "screenbar-icons", InboxLinks {} }
        }
    }
}
