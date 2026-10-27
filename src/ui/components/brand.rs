use dioxus::prelude::*;

use crate::ui::{Route, pages::FeedQuery};

/// The ant (`assets/icons/logo.svg`): the brand mark, and the tab icon.
pub const LOGO: Asset = asset!("/assets/icons/logo.svg");
// tagline for meta and footer
pub const TAGLINE: &str = "Sandhouse: find collaborators, collaborate.";
/// What the site is, for search results and link previews of the pages
/// that are about all of it (Discover).
pub const DESCRIPTION: &str = "Find collaborators and build something great.";

/// The SandHouse mark, linking home. The ant is drawn as a mask over the
/// text color (see brand.css), so it follows the theme.
#[component]
pub fn Brand() -> Element {
    rsx! {
        Link { class: "brand", to: Route::Feed { query: FeedQuery::default() },
            span {
                class: "brand-mark",
                "aria-hidden": "true",
                style: "-webkit-mask-image: url({LOGO}); mask-image: url({LOGO});",
            }
            span { class: "brand-name", "SandHouse" }
        }
    }
}
