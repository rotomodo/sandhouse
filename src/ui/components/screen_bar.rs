//! Phones: the slim bar Messages and the inbox get instead of the top bar,
//! like the one over what's open in a board (`PaneHeader`): a way back to
//! the screen on their left, the title, then Messages and the inbox. Hidden
//! on wide screens, where the top bar stays. See screen_bar.css, and
//! `ui::swipes` for the order of the screens.

use dioxus::prelude::*;

use crate::ui::{
    Route,
    components::{
        InboxLinks,
        icon::{self, Icon},
    },
};

#[component]
pub fn ScreenBar(title: &'static str, back: Route, back_label: &'static str) -> Element {
    rsx! {
        header { class: "screenbar",
            Link { class: "screenbar-back", to: back, title: back_label, "aria-label": back_label,
                span { class: "screenbar-back-icon", Icon { paths: icon::CHEVRON_RIGHT, size: 18 } }
            }
            h1 { class: "screenbar-title", "{title}" }
            div { class: "screenbar-icons", InboxLinks {} }
        }
    }
}
