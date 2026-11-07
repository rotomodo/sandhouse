//! What the native apps check before showing anything: that the server can
//! be reached, and that it still works with this version of the app
//! (`models::app_version`). Until both are known the app shows nothing; if
//! the server can't be reached it says so and keeps trying; if the app is
//! too old it asks for an update. With what it showed last time kept on
//! this device (`ui::cache`), it opens on that straight away instead, with
//! a line saying it's connecting, or offline, until the server answers. A newer version that this one still
//! works with gets a small banner instead. Either one's button updates the
//! app in place where it can (`native::update`), or links to the download
//! page.

use std::time::Duration;

use dioxus::prelude::*;
use models::app_version::{AppVersions, is_older};

use super::server_url;
use crate::components::LOGO;

/// This app's version: the workspace's, which its packages carry.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How long to wait for the server before calling it unreachable.
const TIMEOUT: Duration = Duration::from_secs(8);
/// How soon to try again while the server can't be reached.
const RETRY: Duration = Duration::from_secs(5);
/// How often an app that's open asks again, so one left open for days
/// still hears about a new version (or a new minimum).
const RECHECK: Duration = Duration::from_secs(6 * 60 * 60);

const NATIVE_CSS: Asset = asset!("/assets/styles/native.css");
/// The desktop app's tabs (`native::tabs`); nothing uses it on iOS.
const TABS_CSS: Asset = asset!("/assets/styles/tabs.css");

#[derive(Clone, PartialEq)]
enum Check {
    /// The first answer hasn't come yet.
    Waiting,
    /// No answer, and none before either.
    Unreachable,
    /// The server answered: with its versions, or with `None` when it's
    /// older than this check (a dev stack not rebuilt yet, say), in which
    /// case there's nothing to compare and the app carries on.
    Known(Option<AppVersions>),
}

/// Shows `children` (the app) once the server has answered and this
/// version is new enough.
#[component]
pub fn Gate(children: Element) -> Element {
    let mut check = use_signal(|| Check::Waiting);
    let mut trying = use_signal(|| false);
    let mut dismissed = use_signal(|| None::<String>);

    // Asks now, then again: soon while there's no answer, every few hours
    // once there is. A failed recheck keeps what was known.
    use_future(move || async move {
        loop {
            match versions().await {
                Some(answer) => check.set(Check::Known(answer)),
                None if *check.peek() == Check::Waiting => check.set(Check::Unreachable),
                None => {}
            }
            let wait = if matches!(*check.peek(), Check::Known(_)) { RECHECK } else { RETRY };
            tokio::time::sleep(wait).await;
        }
    });

    let retry = move |_| {
        trying.set(true);
        spawn(async move {
            if let Some(answer) = versions().await {
                check.set(Check::Known(answer));
            }
            trying.set(false);
        });
    };

    // Kept from last time: open on it while the server's unknown. Read once:
    // what's kept doesn't go away while this is up, except by signing out,
    // which needs the server.
    let saved = use_hook(crate::cache::saved);
    let check = check();
    let app = match &check {
        Check::Waiting | Check::Unreachable => saved,
        Check::Known(Some(versions)) => !is_older(VERSION, &versions.minimum),
        Check::Known(None) => true,
    };
    let screen = match &check {
        Check::Waiting | Check::Unreachable if saved => rsx! {},
        Check::Waiting => rsx! {},
        Check::Unreachable => rsx! {
            GateScreen { title: "Can't reach SandHouse",
                p { "Check that you're online. SandHouse keeps trying in the meantime." }
                button {
                    class: "button button-primary",
                    disabled: trying(),
                    onclick: retry,
                    if trying() { "Trying…" } else { "Try again" }
                }
            }
        },
        Check::Known(Some(versions)) if !app => rsx! {
            GateScreen { title: "Time to update",
                p {
                    "This version of SandHouse ({VERSION}) doesn't work with the server any more. "
                    "Get the newest one ({versions.latest}) to carry on."
                }
                UpdateButton { class: "button button-primary", label: "Get the update" }
            }
        },
        Check::Known(_) => rsx! {},
    };
    let banner = match &check {
        Check::Waiting if saved => rsx! {
            div { class: "native-update", role: "status", span { "Connecting…" } }
        },
        Check::Unreachable if saved => rsx! {
            div { class: "native-update", role: "status",
                span { "Offline: showing what's on this device." }
                button {
                    class: "button button-primary button-small",
                    disabled: trying(),
                    onclick: retry,
                    if trying() { "Trying…" } else { "Try again" }
                }
            }
        },
        Check::Known(Some(versions)) if app && is_older(VERSION, &versions.latest)
            && dismissed().as_deref() != Some(versions.latest.as_str()) => {
            let latest = versions.latest.clone();
            rsx! {
                div { class: "native-update", role: "status",
                    span { "SandHouse {latest} is out." }
                    UpdateButton { class: "button button-primary button-small", label: "Update" }
                    button {
                        class: "native-update-close",
                        "aria-label": "Not now",
                        title: "Not now",
                        // Until the next version, or the next launch.
                        onclick: move |_| dismissed.set(Some(latest.clone())),
                        "×"
                    }
                }
            }
        }
        _ => rsx! {},
    };
    // The app in the same place whatever the check says, so it isn't made
    // again when the answer comes.
    rsx! {
        document::Stylesheet { href: NATIVE_CSS }
        document::Stylesheet { href: TABS_CSS }
        if app {
            {children}
        }
        {screen}
        {banner}
    }
}

/// Gets the new version: in place where this copy can update itself
/// (`native::update`, desktop only), or else from the download page.
#[component]
fn UpdateButton(class: &'static str, label: &'static str) -> Element {
    #[cfg(feature = "desktop")]
    if super::update::available() {
        return rsx! {
            super::update::InstallButton { class, label, fallback: update_url() }
        };
    }
    rsx! {
        a { class, href: update_url(), {label} }
    }
}

/// A whole-window message in place of the app.
#[component]
fn GateScreen(title: &'static str, children: Element) -> Element {
    rsx! {
        main { class: "native-gate",
            span {
                class: "native-gate-mark",
                "aria-hidden": "true",
                style: "-webkit-mask-image: url({LOGO}); mask-image: url({LOGO});",
            }
            h1 { {title} }
            {children}
        }
    }
}

/// What the server says (see `Check::Known`), or `None` if it can't be
/// reached in time.
async fn versions() -> Option<Option<AppVersions>> {
    match tokio::time::timeout(TIMEOUT, api::app_version()).await.ok()? {
        Ok(versions) => Some(Some(versions)),
        Err(err) if answered_without_check(&err) => Some(None),
        Err(_) => None,
    }
}

/// Whether the server answered but doesn't have the version check: a 404,
/// or a page that isn't the answer. Anything else (no connection, a time
/// out, a 502 from the proxy with the app down) means it can't be used.
fn answered_without_check(err: &ServerFnError) -> bool {
    let status = match err {
        ServerFnError::ServerError { code, .. } => Some(*code),
        ServerFnError::Request(err) => err.status_code(),
        ServerFnError::Deserialization(_) => return true,
        _ => None,
    };
    status == Some(404)
}

/// Where to get a new version, when the app can't update itself. A plain
/// link out of the app, which the web view hands to the system's browser.
/// The download page covers Windows, Linux and the Mac; once the iOS app is
/// in the App Store, it should link to its listing there.
fn update_url() -> String {
    format!("{}/download", server_url())
}
