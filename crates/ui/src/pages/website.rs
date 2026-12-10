//! The website's pages for newcomers and search engines, as the apps have
//! them: not at all. Every link to About, the help centre, Download, the
//! blog or the feature pages in the apps opens the website in the system's browser
//! (`components::WebsiteLink`). These stand in for them at the same
//! addresses, for a link that lands on one anyway (from a post, say): a
//! line saying where it is, and a button to open it there. Support and the
//! policies are in the apps. The admin page, only ever built into the web
//! app, has a stand-in here too.

use dioxus::prelude::*;

use crate::{
    Route,
    components::{TopBar, WebsiteLink},
};

#[component]
fn OnTheWebsite(route: Route, title: &'static str) -> Element {
    rsx! {
        TopBar {}
        main { class: "legal-page",
            div { class: "markdown",
                h1 { "{title}" }
                p { "This is on the SandHouse website." }
                p {
                    WebsiteLink { class: "button button-primary", to: route, "Open in your browser" }
                }
            }
        }
    }
}

#[component]
pub fn About() -> Element {
    rsx! { OnTheWebsite { route: Route::About {}, title: "About SandHouse" } }
}

/// Every admin page's stand-in, whichever one the address is: the pages
/// under it are never shown.
#[component]
pub fn AdminLayout() -> Element {
    rsx! { OnTheWebsite { route: use_route::<Route>(), title: "Admin" } }
}

#[component]
pub fn Admin() -> Element {
    rsx! {}
}

#[component]
pub fn AdminReports() -> Element {
    rsx! {}
}

#[component]
pub fn AdminSuspended() -> Element {
    rsx! {}
}

#[component]
pub fn AdminUsers(q: String, source: String, sign_in: String, status: String, joined: String) -> Element {
    let _ = (q, source, sign_in, status, joined);
    rsx! {}
}

#[component]
pub fn AdminUserPage(user: uuid::Uuid) -> Element {
    let _ = user;
    rsx! {}
}

#[component]
pub fn AdminSources(since: String) -> Element {
    let _ = since;
    rsx! {}
}

#[component]
pub fn Download() -> Element {
    rsx! { OnTheWebsite { route: Route::Download {}, title: "Get the app" } }
}

#[component]
pub fn Docs() -> Element {
    rsx! { OnTheWebsite { route: Route::Docs {}, title: "Help" } }
}

#[component]
pub fn DocsArticle(slug: String) -> Element {
    rsx! { OnTheWebsite { route: Route::DocsArticle { slug }, title: "Help" } }
}

#[component]
pub fn Blog() -> Element {
    rsx! { OnTheWebsite { route: Route::Blog {}, title: "Blog" } }
}

#[component]
pub fn BlogArticle(slug: String) -> Element {
    rsx! { OnTheWebsite { route: Route::BlogArticle { slug }, title: "Blog" } }
}

#[component]
pub fn Features() -> Element {
    rsx! { OnTheWebsite { route: Route::Features {}, title: "Features" } }
}

#[component]
pub fn FeaturePage(slug: String) -> Element {
    rsx! { OnTheWebsite { route: Route::FeaturePage { slug }, title: "Features" } }
}
