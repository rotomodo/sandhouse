//! What the browser's history says about how you got here, for back arrows
//! (`components::BackButton`) and for putting the feed back as you left it
//! (`pages::feed`).
//!
//! The router doesn't say whether a navigation was a click or Back, nor
//! whether going back would leave the site, so a small script keeps count:
//! every `pushState` (a click on a link) is a step into the site, every
//! `popstate` (Back, or Forward) a step out. Forward counting as a step out
//! is wrong, but only ever makes a back arrow fall back to its link, never
//! leave the site. The script also notes whether the last navigation was a
//! `popstate`.
//!
//! Dioxus's `WebHistory` stores each entry's scroll position as its state,
//! `[x, y]`, when you leave it; Back scrolls there before the page has
//! re-rendered, so pages that rebuild their content (the feed) read it to
//! scroll again once they have.

use dioxus::prelude::*;

use crate::Route;

/// The page before this one inside the shell, whichever way you came (a
/// link, Back or Forward); `None` on the first. Provided by the shell, kept
/// by `RouteTrail`.
#[derive(Clone, Copy)]
pub(crate) struct Trail {
    pub prev: Signal<Option<Route>>,
}

pub(crate) fn use_trail() -> Trail {
    use_context()
}

/// Keeps `Trail` up to date. Rendered once, by the shell.
#[component]
pub(crate) fn RouteTrail() -> Element {
    let route = use_route::<Route>();
    let mut trail = use_trail();
    let mut current = use_signal(|| None::<Route>);
    use_effect(install);
    use_effect(use_reactive!(|route| {
        let last = current.replace(Some(route.clone()));
        if last.as_ref() != Some(&route) {
            trail.prev.set(last);
        }
    }));
    rsx! {}
}

/// Installs the counter, once per page load.
fn install() {
    document::eval(
        "if (!window.__shNav) {
            const nav = { depth: 0, popped: false };
            window.__shNav = nav;
            const push = history.pushState.bind(history);
            history.pushState = function (...args) {
                nav.depth += 1;
                nav.popped = false;
                return push(...args);
            };
            // Captured, so it runs before the router's own listener, which
            // re-renders (and so asks `returned_to`) before it returns.
            window.addEventListener('popstate', () => {
                nav.depth = Math.max(0, nav.depth - 1);
                nav.popped = true;
            }, { capture: true });
        }",
    );
}

/// Whether Back stays on the site. The apps' history is the router's own,
/// in memory, which knows; the browser's is counted (above).
pub(crate) async fn can_go_back() -> bool {
    if cfg!(feature = "native") {
        return navigator().can_go_back();
    }
    document::eval("return (window.__shNav?.depth ?? 0) > 0;").join::<bool>().await.unwrap_or(false)
}

thread_local! {
    /// Set by `go_back` until the page it lands on asks (`came_back`).
    static WENT_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Goes Back, noting so for the page it lands on (`came_back`). The app's
/// own ways back (arrows, swipes) all go through here.
pub(crate) fn go_back() {
    WENT_BACK.set(true);
    navigator().go_back();
}

/// What every back arrow does (`components::BackLink`): Back while that
/// stays in the app, as swiping does (`ui::swipes`), so the two agree;
/// otherwise `fallback`, in this page's place, so Back from there doesn't
/// come here again.
pub(crate) async fn back_or(fallback: Route) {
    if can_go_back().await {
        go_back();
    } else {
        navigator().replace(fallback);
    }
}

/// Leaves a page whose thing is gone (trashed, declined, moved) for `to`,
/// in its place, so Back skips it.
pub(crate) fn leave_for(to: Route) {
    navigator().replace(to);
}

/// Whether the page just arrived at came by Back: the app's own ways
/// (`go_back`), or on the web the browser's. Ask once per arrival: it
/// forgets the app's own Back as it answers.
pub(crate) async fn came_back() -> bool {
    if WENT_BACK.take() {
        return true;
    }
    if cfg!(feature = "native") {
        return false;
    }
    document::eval("return !!window.__shNav?.popped;").join::<bool>().await.unwrap_or(false)
}

/// `can_go_back`, as a JS expression that says so when it's evaluated (for
/// `ui::swipes`, which hands it to its script).
pub(crate) fn can_go_back_js() -> String {
    if cfg!(feature = "native") {
        navigator().can_go_back().to_string()
    } else {
        "((window.__shNav?.depth ?? 0) > 0)".to_owned()
    }
}

thread_local! {
    /// In the apps: whether the page showing was reached with Back. Kept by
    /// the history every navigation there goes through
    /// (`native::to_top`), which also notes where each page was scrolled
    /// to when you left it (`window.__shScroll`, by path): the router's
    /// history keeps no scroll positions.
    static ON_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// In the apps: whether the page just arrived at came by Back.
#[cfg(feature = "native")]
pub(crate) fn arrived(by_back: bool) {
    ON_BACK.set(by_back);
}

/// Whether this page surely wasn't reached with Back: known at once in the
/// apps, while the browser has to be asked (`returned_to`).
pub(crate) fn surely_not_back() -> bool {
    cfg!(feature = "native") && !ON_BACK.get()
}

/// If this page was reached with Back (or Forward, in the browser), where
/// it was scrolled to when you left it.
pub(crate) async fn returned_to() -> Option<f64> {
    if cfg!(feature = "native") {
        if !ON_BACK.get() {
            return None;
        }
        let here = dioxus::history::history().current_route();
        let read = document::eval("const path = await dioxus.recv(); return window.__shScroll?.[path] ?? 0;");
        let _ = read.send(here);
        return read.join::<f64>().await.ok();
    }
    document::eval(
        "if (!window.__shNav?.popped) return null;
         const state = history.state;
         return Array.isArray(state) && typeof state[1] === 'number' ? state[1] : 0;",
    )
    .join::<Option<f64>>()
    .await
    .ok()
    .flatten()
}

/// Scrolls the window to `y`, once the page has laid out.
pub(crate) fn scroll_to(y: f64) {
    let _ =
        document::eval("const y = await dioxus.recv(); requestAnimationFrame(() => window.scrollTo(0, y));").send(y);
}
