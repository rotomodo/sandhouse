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
//! - a page on another site (`http`, `https`) opens in the system's
//!   browser, and so does the rest of the server's own website
//!   (`components::WebsiteLink` sends it there on purpose), whoever made
//!   the link. Dioxus does that itself only for a click that reaches its
//!   own listeners and isn't stopped on the way, and never for
//!   `window.open`, so it's done here, and Dioxus's own is switched off:
//!   one click, one tab;
//! - anything else (`mailto:`) goes where the web view sends it, the
//!   system's handler.
//!
//! Other links Dioxus made with a handler (`Link`, `DownloadLink`) are
//! theirs, and so are the Markdown editor's, which it follows on mousedown
//! (`js/src/markdown/links.js`).
//!
//! `window.open` goes nowhere in a web view either, and the Markdown
//! editor opens a link to another site with it (`js/src/markdown/editor.js`),
//! so in the apps it's taken over too: another site's page goes to the
//! system's browser, and the rest (the presenter view's window) to the
//! real one.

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
  // Dioxus opens a link whose click it hears in the system's browser too
  // (its interpreter's `intercept_link_redirects`): with both, one click
  // would open it twice. This is the one place that does.
  if (window.interpreter) window.interpreter.intercept_link_redirects = false;
  // A file on the server, to download.
  const serverFile = (url) => url.origin === server && url.pathname.startsWith("/api/");
  // A page on another site (or the website), for the system's browser.
  const outside = (url) =>
    (url.protocol === "http:" || url.protocol === "https:") && url.host !== location.host && !serverFile(url);
  window.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const target = event.target instanceof Element ? event.target : event.target?.parentElement;
    const link = target?.closest("a[href]");
    // The Markdown editor's: it follows them on mousedown itself (through
    // `window.open`, below, for another site), so this click would be a
    // second tab (`cm-md-follows`: `js/src/markdown/links.js`).
    if (!link || link.closest(".cm-md-follows")) return;
    const href = link.getAttribute("href") ?? "";
    if (href === "" || href.startsWith("#")) return;
    let url;
    try { url = new URL(href, location.href); } catch (_) { return; }
    if (outside(url)) {
      event.preventDefault();
      dioxus.send({ path: url.href, outside: true });
      return;
    }
    if (link.hasAttribute("data-dioxus-id")) return;
    // Not by origin: the app's own scheme's is "null", as any other's is.
    const here = url.protocol === location.protocol && url.host === location.host;
    const file = serverFile(url) || (here && url.pathname.startsWith("/api/"));
    if (!(here || file)) return;
    event.preventDefault();
    const path = url.pathname + url.search + url.hash;
    dioxus.send({ path, file, name: link.getAttribute("download") ?? "" });
  }, true);
  const open = window.open.bind(window);
  window.open = (target, ...rest) => {
    let url;
    try { url = new URL(String(target ?? ""), location.href); } catch (_) { return open(target, ...rest); }
    if (!outside(url)) return open(target, ...rest);
    dioxus.send({ path: url.href, outside: true });
    return null;
  };
}
await new Promise(() => {});
"##;

/// A link the page handed over.
#[derive(Deserialize)]
struct Clicked {
    /// The path, or for a page on another site, the whole address.
    path: String,
    /// On another site: for the system's browser.
    #[serde(default)]
    outside: bool,
    /// On the server, under `/api/`.
    #[serde(default)]
    file: bool,
    /// Its `download` name, if it has one.
    #[serde(default)]
    name: String,
}

/// Follows those links, and says when a download (or the browser) fails. Once, at the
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
            if clicked.outside {
                match webbrowser::open(&clicked.path) {
                    Ok(()) => error.set(None),
                    Err(_) => error.set(Some(format!("Couldn't open {} in your browser", clicked.path))),
                }
            } else if clicked.file {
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
