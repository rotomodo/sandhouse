//! Sharing a link the platform's own way (`share`), and the Share button
//! the board overview has (`ShareButton`); copying one (`copy_link`, or
//! `copy_link_shown` to show it too) or any text (`copy_text`), and
//! the Public button atop a public wiki's pages (`PublicButton`). Sharing:
//!
//! - The iOS app: the share sheet (`UIActivityViewController`), with
//!   Messages, Mail, AirDrop, Copy and the rest.
//! - The Mac app: the share menu (`NSSharingServicePicker`), under the
//!   button.
//! - Browsers, and the Windows and Linux apps: the Web Share API where
//!   there is one (Safari, Chrome and Edge on phones, Windows and macOS),
//!   which opens the system's own share sheet; otherwise the link is
//!   copied, and the button says so.
//!
//! Links are always the website's (`https://sandhouse.app/…`), never the
//! app's own address, so they open for whoever gets them.

use dioxus::prelude::*;

use crate::{
    Route,
    components::icon::{self, Icon},
    sleep,
};

/// How long "Link copied" shows, in milliseconds.
const COPIED_MS: u32 = 2_000;

/// How a share went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    /// The share sheet opened (and may have been closed again: the
    /// platform doesn't say).
    Opened,
    /// No share sheet here, so the link was copied instead.
    Copied,
    /// Neither worked (the clipboard was refused).
    Failed,
}

/// Shares `route`'s link, titled `title`. `anchor` is the id of the element
/// the share menu should point at (the Mac's, an iPad's); `None` centers it.
pub async fn share(route: &Route, title: &str, anchor: Option<&str>) -> Shared {
    let path = route.to_string();
    #[cfg(all(feature = "native", any(target_os = "ios", all(feature = "desktop", target_os = "macos"))))]
    {
        let url = format!("{}{path}", crate::native::server_url());
        let rect = match anchor {
            Some(anchor) => anchor_rect(anchor).await,
            None => None,
        };
        match crate::native::share::show(&url, title, rect) {
            Ok(()) => return Shared::Opened,
            // Copying still gets the link to them.
            Err(err) => dioxus::logger::tracing::warn!("share sheet: {err}"),
        }
    }
    #[cfg(not(all(feature = "native", any(target_os = "ios", all(feature = "desktop", target_os = "macos")))))]
    let _ = anchor;
    web_share(&path, title).await
}

/// The Web Share API if there's one, else the clipboard.
async fn web_share(path: &str, title: &str) -> Shared {
    // The app's own pages aren't at a web address; the website's are.
    #[cfg(feature = "native")]
    let origin = Some(crate::native::server_url());
    #[cfg(not(feature = "native"))]
    let origin = None::<&str>;
    let eval = document::eval(
        r#"const [origin, path, title] = await dioxus.recv();
        const url = (origin ?? location.origin) + path;
        if (navigator.share) {
            try { await navigator.share({ title, url }); return "opened"; }
            catch (err) { if (err && err.name === "AbortError") return "opened"; }
        }
        try { await navigator.clipboard.writeText(url); return "copied"; }
        catch (err) { return "failed"; }"#,
    );
    if eval.send((origin, path, title)).is_err() {
        return Shared::Failed;
    }
    match eval.join::<String>().await.as_deref() {
        Ok("opened") => Shared::Opened,
        Ok("copied") => Shared::Copied,
        _ => Shared::Failed,
    }
}

/// Copies `route`'s link, the website's, to the clipboard; whether it
/// could.
pub async fn copy_link(route: &Route) -> bool {
    copy_link_shown(route).await.copied
}

/// What `copy_link_shown` did: the link, for showing beside the button
/// (to select by hand when the clipboard refused), and whether it's
/// copied.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedLink {
    pub link: String,
    pub copied: bool,
}

/// `copy_link`, saying which link it was: the whole address, as whoever
/// gets it opens it.
pub async fn copy_link_shown(route: &Route) -> CopiedLink {
    // The app's own pages aren't at a web address; the website's are.
    #[cfg(feature = "native")]
    let link = format!("{}{route}", crate::native::server_url());
    #[cfg(not(feature = "native"))]
    let link = route.to_string();
    let eval = document::eval(
        "const link = new URL(await dioxus.recv(), location.href).href;
         try { await navigator.clipboard.writeText(link); return [link, true]; }
         catch (err) { return [link, false]; }",
    );
    if eval.send(link.clone()).is_err() {
        return CopiedLink { link, copied: false };
    }
    match eval.join::<(String, bool)>().await {
        Ok((link, copied)) => CopiedLink { link, copied },
        Err(_) => CopiedLink { link, copied: false },
    }
}

/// Copies `text` to the clipboard as it is; whether it could.
pub async fn copy_text(text: &str) -> bool {
    let eval = document::eval(
        "const text = await dioxus.recv();
         try { await navigator.clipboard.writeText(text); return true; }
         catch (err) { return false; }",
    );
    if eval.send(text).is_err() {
        return false;
    }
    eval.join::<bool>().await.unwrap_or(false)
}

/// Where `id` is in the page, in CSS pixels (the webview's points):
/// `[x, y, width, height]` from its top left.
#[cfg(all(feature = "native", any(target_os = "ios", all(feature = "desktop", target_os = "macos"))))]
async fn anchor_rect(id: &str) -> Option<[f64; 4]> {
    let eval = document::eval(
        "const el = document.getElementById(await dioxus.recv()); if (!el) return null; \
         const r = el.getBoundingClientRect(); return [r.x, r.y, r.width, r.height];",
    );
    eval.send(id).ok()?;
    eval.join::<Option<[f64; 4]>>().await.ok().flatten()
}

/// A Share button for `route`. Says "Link copied" for a moment when the
/// platform had no share sheet and the link was copied instead.
#[component]
pub fn ShareButton(
    route: Route,
    /// What the share sheet calls it: the board's name, say.
    title: String,
    /// Shown on hover, and to screen readers.
    #[props(default = "Share".to_owned())]
    hint: String,
) -> Element {
    let mut state = use_signal(|| None::<Shared>);
    let id = use_hook(|| format!("share-{}", uuid::Uuid::new_v4().simple()));
    let anchor = id.clone();

    let onclick = move |_| {
        let (route, title, anchor) = (route.clone(), title.clone(), anchor.clone());
        spawn(async move {
            let shared = share(&route, &title, Some(&anchor)).await;
            if shared != Shared::Opened {
                state.set(Some(shared));
                sleep(COPIED_MS).await;
                state.set(None);
            }
        });
    };

    let (text, paths, tip) = match state() {
        Some(Shared::Copied) => ("Link copied", icon::CHECK, "Link copied".to_owned()),
        Some(Shared::Failed) => {
            ("Share", icon::SHARE, "Couldn't share; copy the link from the address bar instead".to_owned())
        }
        _ => ("Share", icon::SHARE, hint),
    };
    rsx! {
        button {
            id,
            class: "button button-ghost button-small",
            r#type: "button",
            title: "{tip}",
            onclick,
            Icon { paths, size: 14 }
            "{text}"
        }
        if state() == Some(Shared::Failed) {
            span { class: "visually-hidden", role: "status", "{tip}" }
        }
    }
}

/// "Public", atop a page that anyone with the link can read. On the website
/// it opens `route`, the page as they see it, in a new tab. The apps have
/// no tabs to open it in, so there it copies the page's link (the
/// website's) instead, and says so for a moment.
#[component]
pub fn PublicButton(route: Route) -> Element {
    let mut copied = use_signal(|| None::<bool>);
    let class = "button button-ghost button-small wk-head-button wr-public-badge";

    if !cfg!(feature = "native") {
        return rsx! {
            Link { class, to: route, new_tab: true,
                title: "This wiki is public: read this page as anyone with the link does",
                Icon { paths: icon::LINK_OUT, size: 14 }
                span { class: "wk-head-label", "Public" }
            }
        };
    }
    let onclick = move |_| {
        let route = route.clone();
        spawn(async move {
            copied.set(Some(copy_link(&route).await));
            sleep(COPIED_MS).await;
            copied.set(None);
        });
    };
    let (paths, label, tip) = match copied() {
        Some(true) => (icon::CHECK, "Link copied", "Link copied"),
        Some(false) => (icon::LINK, "Public", "Couldn't copy the link"),
        None => (icon::LINK, "Public", "This wiki is public: copy this page's link, for anyone to read"),
    };
    rsx! {
        button { class, r#type: "button", title: tip, onclick,
            Icon { paths, size: 14 }
            span { class: "wk-head-label", "{label}" }
        }
        if copied().is_some() {
            span { class: "visually-hidden", role: "status", "{tip}" }
        }
    }
}
