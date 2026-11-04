//! Links to the website's own pages (About, Help, Support, Download, the
//! policies). On the web they're links like any other. The apps don't
//! carry those pages (`pages::website`): there the link is the page's
//! address on the website, which the app hands to the system's browser, as
//! it does every outside link (Dioxus's `browser_open`).

use dioxus::prelude::*;

use crate::Route;

/// A link to one of the website's pages; see the module comment.
#[component]
pub fn WebsiteLink(
    to: Route,
    #[props(default)] class: String,
    #[props(default)] role: Option<String>,
    children: Element,
) -> Element {
    // The page's address on the website (`https://sandhouse.app/about`).
    #[cfg(feature = "native")]
    return rsx! {
        a { class, role, href: "{crate::native::server_url()}{to}", {children} }
    };
    #[cfg(not(feature = "native"))]
    rsx! {
        Link { class, role, to, {children} }
    }
}
