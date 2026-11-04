//! Notifications outside the app's window (`backend::push` has the server
//! side, and docs/guides/notifications.md the whole picture):
//!
//! - **iOS**: pushes through APNs. The app asks permission, registers for
//!   them (`apple`), and hands the server its device token with its session,
//!   so signing out stops them. iOS shows them; a tap opens the app on the
//!   path the push carries.
//! - **The desktop apps**: system notifications, shown by the app itself
//!   while it runs. Whenever the gateway says the badge counts changed, it
//!   asks what's new (`api::push::recent`) and shows what isn't on screen
//!   already: everything while the window's in the background, and while
//!   it's in front, what's about another page. The Mac's go through
//!   UserNotifications (`apple`), Windows' through WinRT toasts
//!   (`windows`), Linux's through the desktop's notification service over
//!   D-Bus (`linux`).
//!
//! Clicking one, anywhere, goes to its page (`Notifications`), and the
//! Apple platforms' icon badge counts what's waiting (`set_badge`).

use std::{collections::VecDeque, sync::Mutex};

use dioxus::prelude::*;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::Route;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(all(feature = "desktop", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "desktop", target_os = "windows"))]
mod windows;

/// Paths of notifications clicked, oldest first, for `Notifications` to go
/// to. Filled from whatever thread the platform calls back on.
static CLICKED: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static CLICKED_WAKE: Notify = Notify::const_new();

/// The path on screen, so what's about it isn't shown again.
static SHOWING: Mutex<String> = Mutex::new(String::new());

/// A notification was clicked (or tapped): go to `path`. Any thread.
fn clicked(path: String) {
    CLICKED.lock().unwrap().push_back(path);
    CLICKED_WAKE.notify_one();
}

/// Whether `path` is the page on screen.
fn showing(path: &str) -> bool {
    *SHOWING.lock().unwrap() == path
}

/// The number on the app's icon (the Mac's dock, the iPhone's home screen):
/// everything waiting, as the top bar's dots count it. Nothing elsewhere.
pub fn set_badge(count: i64) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    apple::set_badge(count);
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    let _ = count;
}

/// Notifications for `me`, signed in: asks permission the first time, keeps
/// them coming (the iOS app's device token, the desktop's check for what's
/// new), and goes where a clicked one says. Rendered by the shell, once.
#[component]
pub fn Notifications(me: Uuid) -> Element {
    let route = use_route::<Route>();
    use_effect(use_reactive!(|route| {
        *SHOWING.lock().unwrap() = route.to_string();
    }));

    // Clicked ones, including the one that launched the app.
    use_future(|| async {
        loop {
            let next = CLICKED.lock().unwrap().pop_front();
            let Some(path) = next else {
                CLICKED_WAKE.notified().await;
                continue;
            };
            let Ok(route) = path.parse::<Route>() else {
                eprintln!("sandhouse: a notification for {path}, which isn't a page");
                continue;
            };
            #[cfg(feature = "desktop")]
            bring_to_front();
            navigator().push(route);
        }
    });

    #[cfg(target_os = "ios")]
    use_future(apple::push_device);
    #[cfg(feature = "desktop")]
    {
        let news = crate::gateway::use_topic(models::gateway::Topic::Inbox(me));
        use_future(move || desktop::watch(news));
    }
    #[cfg(not(feature = "desktop"))]
    let _ = me;
    rsx! {}
}

/// Shows the window, in front, for a clicked notification.
#[cfg(feature = "desktop")]
fn bring_to_front() {
    let window = super::platform::window();
    window.window.set_visible(true);
    window.window.set_minimized(false);
    window.window.set_focus();
}

#[cfg(feature = "desktop")]
mod desktop {
    use models::{gateway::SAFETY_POLL_MS, push::PushNotice};

    use crate::gateway::TopicWatch;

    /// How often to look while the gateway's down, in milliseconds.
    const POLL_MS: u32 = 60_000;

    /// Asks what's new each time the badge counts change, and shows it.
    pub async fn watch(news: TopicWatch) {
        if !super::platform_ready().await {
            return;
        }
        // Where to start: nothing from before the app opened.
        let mut cursor = loop {
            match api::push::recent(None).await {
                Ok(feed) => break feed.cursor,
                Err(_) => news.changed(POLL_MS).await,
            }
        };
        loop {
            news.changed(POLL_MS.max(SAFETY_POLL_MS)).await;
            let Ok(feed) = api::push::recent(Some(cursor)).await else { continue };
            cursor = feed.cursor;
            for notice in feed.notices {
                if worth_showing(&notice) {
                    super::show(&notice);
                }
            }
        }
    }

    /// Everything while the window's in the background; in front, only
    /// what's about another page.
    fn worth_showing(notice: &PushNotice) -> bool {
        let focused = super::super::platform::window().window.is_focused();
        !(focused && super::showing(&notice.path))
    }
}

/// Asks permission where the platform wants it asked; false if there's no
/// way to show any here.
#[cfg(feature = "desktop")]
async fn platform_ready() -> bool {
    #[cfg(target_os = "macos")]
    return apple::ask().await;
    #[cfg(target_os = "windows")]
    return windows::ready();
    #[cfg(target_os = "linux")]
    return true;
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    return false;
}

/// Shows one.
#[cfg(feature = "desktop")]
fn show(notice: &models::push::PushNotice) {
    #[cfg(target_os = "macos")]
    apple::show(notice);
    #[cfg(target_os = "windows")]
    windows::show(notice);
    #[cfg(target_os = "linux")]
    linux::show(notice);
}
