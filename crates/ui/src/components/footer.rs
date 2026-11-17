use dioxus::prelude::*;

use super::contact::ContactLink;
use super::WebsiteLink;
use crate::Route;
use super::brand::TAGLINE;

/// Whether the server is up and can reach its database: a pill that's green
/// when it is. Asked in the browser, after the page is up: a page never
/// waits on it.
#[component]
fn BackendStatus() -> Element {
    let health = use_resource(api::status);

    let (class, label) = match &*health.read() {
        None => ("status status-pending", "checking…"),
        Some(Ok(h)) if h.is_ok() => ("status status-ok", "api ok"),
        Some(Ok(_)) => ("status status-down", "api degraded"),
        Some(Err(_)) => ("status status-down", "api unreachable"),
    };

    rsx! {
        span { class, span { class: "dot" } "{label}" }
    }
}

#[component]
pub fn Footer() -> Element {
    rsx! {
        footer { class: "footer",
            span { class: "footer-tagline", {TAGLINE} }
            nav { class: "footer-links", "aria-label": "About SandHouse",
                // Phones: just this, the page with the rest (`pages::support`).
                Link { class: "footer-link footer-phone", to: Route::Support {}, "Help" }
                // The website's pages: in the apps, these open it in the
                // browser (`WebsiteLink`).
                WebsiteLink { class: "footer-link", to: Route::About {}, "About" }
                WebsiteLink { class: "footer-link", to: Route::Docs {}, "Help" }
                // Already in the app: no point offering it, nor the blog
                // and the feature pages, which are for search engines.
                if !cfg!(feature = "native") {
                    Link { class: "footer-link", to: Route::Features {}, "Features" }
                    Link { class: "footer-link", to: Route::Blog {}, "Blog" }
                    Link { class: "footer-link", to: Route::Download {}, "Get the app" }
                }
                // In the apps too: App Review wants them there, and the
                // contact form sends as the account you're signed in to.
                Link { class: "footer-link", to: Route::Terms {}, "Terms" }
                Link { class: "footer-link", to: Route::Privacy {}, "Privacy" }
                ContactLink {}
                // Plain link: a JSON endpoint, not a page the router knows.
                // A developer's check, so not in the apps.
                if !cfg!(feature = "native") {
                    a { class: "footer-status", href: "/api/health", title: "Server status", BackendStatus {} }
                }
            }
        }
    }
}
