//! Links in the page that the app has to follow itself: those in what
//! people wrote (rendered Markdown in pages, cards and messages) and any
//! other plain `a` that Dioxus didn't make with a click handler.
//!
//! A web view in the app can't go to another page: Dioxus stops it, and
//! hands the link to the system's browser instead, which can't open a
//! path like `/boards/…` or `/api/…`. So, for a click on such a link:
//!
//! - a path in the app (`/boards/…`, `/u/…`) goes through the router, as a
//!   `Link` would;
//! - a file on the server (`/api/…`, or the same on the server's full
//!   address) is downloaded (`components::download`), with any error shown
//!   in the corner;
//! - anything else (other sites, `mailto:`) is left to Dioxus, which opens
//!   it in the system's browser, and so is the rest of the server's own
//!   website (`components::WebsiteLink` opens it there on purpose).
//!
//! Links Dioxus made with a handler (`Link`, `DownloadLink`) are theirs.

use dioxus::prelude::*;
use serde::Deserialize;

use crate::Route;

/// Listens before the page's own listeners (the capture phase), so it
/// sees the click first. It doesn't stop the click, so a card around the
/// link still hears it, as in a browser.
const LINKS_JS: &str = r##"
if (!window.__sandhouseLinks) {
  window.__sandhouseLinks = true;
  const server = await dioxus.recv();
  window.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const target = event.target instanceof Element ? event.target : event.target?.parentElement;
    const link = target?.closest("a[href]");
    if (!link || link.hasAttribute("data-dioxus-id")) return;
    const href = link.getAttribute("href") ?? "";
    if (href === "" || href.startsWith("#")) return;
    let url;
    try { url = new URL(href, location.href); } catch (_) { return; }
    const path = url.pathname + url.search + url.hash;
    // Not by origin: the app's own scheme's is "null", as any other's is.
    const here = url.protocol === location.protocol && url.host === location.host;
    const file = url.pathname.startsWith("/api/");
    if (!(here || (url.origin === server && file))) return;
    event.preventDefault();
    dioxus.send({ path, file, name: link.getAttribute("download") ?? "" });
  }, true);
}
await new Promise(() => {});
"##;

/// A link the page handed over.
#[derive(Deserialize)]
struct Clicked {
    path: String,
    /// On the server, under `/api/`.
    file: bool,
    /// Its `download` name, if it has one.
    name: String,
}

/// Follows those links, and says when a download fails. Once, at the
/// app's root, over every screen.
#[component]
pub fn ServerLinks() -> Element {
    let mut error = use_signal(|| None::<String>);
    use_future(move || async move {
        let mut page = document::eval(LINKS_JS);
        if page.send(server_origin()).is_err() {
            return;
        }
        while let Ok(clicked) = page.recv::<Clicked>().await {
            if clicked.file {
                let name = if clicked.name.is_empty() { file_name(&clicked.path) } else { clicked.name };
                spawn(async move {
                    match crate::components::download::download(&clicked.path, &name).await {
                        Ok(()) => error.set(None),
                        Err(why) => error.set(Some(why)),
                    }
                });
            } else if let Ok(route) = clicked.path.parse::<Route>() {
                navigator().push(route);
            }
        }
    });
    let Some(why) = error() else { return rsx! {} };
    rsx! {
        div { class: "native-update", role: "alert",
            span { "{why}" }
            button {
                class: "native-update-close",
                "aria-label": "Close",
                title: "Close",
                onclick: move |_| error.set(None),
                "×"
            }
        }
    }
}

/// The server's origin, as the page writes one (`https://sandhouse.app`).
fn server_origin() -> String {
    url::Url::parse(super::server_url()).map(|url| url.origin().ascii_serialization()).unwrap_or_default()
}

/// A name for a file from its path, until the server gives its own: the
/// last part, decoded, without the query.
fn file_name(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    let decoded = super::download::percent_decode(last).unwrap_or_else(|| last.to_owned());
    if decoded.trim().is_empty() { "download".to_owned() } else { decoded }
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn names_a_file_from_its_path() {
        assert_eq!(file_name("/api/channel-files/abc"), "abc");
        assert_eq!(file_name("/api/files/report%20final.pdf?download"), "report final.pdf");
        assert_eq!(file_name("/api/files/a+b.txt"), "a+b.txt");
        assert_eq!(file_name("/api/"), "download");
    }
}
