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

use dioxus::logger::tracing;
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

/// What's waiting, on the app's icon: everything, as the top bar's dots
/// count it. A number on the Mac's dock and the iPhone's home screen, and
/// on Linux in docks and task bars that read the launcher count (KDE's,
/// Ubuntu's, Dash to Dock); a dot on the Windows task bar.
pub fn set_badge(count: i64) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    apple::set_badge(count);
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    linux::set_badge(count);
    #[cfg(all(feature = "desktop", target_os = "windows"))]
    windows::set_badge(count);
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        all(feature = "desktop", any(target_os = "linux", target_os = "windows"))
    )))]
    let _ = count;
}

/// Notifications for `me`, signed in: asks permission the first time, keeps
/// them coming (the iOS app's device token, the desktop's check for what's
/// new), and goes where a clicked one says. Rendered by the shell, once.
#[component]
pub fn Notifications(me: Uuid) -> Element {
    // The main window's job: a second one (the presenter view's) would show
    // each one twice. The same for the window's life, so the hooks below
    // don't change between renders.
    if super::in_second_window() {
        return rsx! {};
    }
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
                tracing::warn!("a notification for {path}, which isn't a page");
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

/// Shows the window, in front: for a clicked notification, or another copy
/// of the app launched (`native::instance`).
#[cfg(feature = "desktop")]
pub(in crate::native) fn bring_to_front() {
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
            let window = super::super::platform::window();
            let focused = window.window.is_focused();
            let new: Vec<_> = feed.notices.into_iter().filter(|notice| worth_showing(focused, notice)).collect();
            if new.is_empty() {
                continue;
            }
            for notice in at_once(new) {
                super::show(&notice);
            }
            // The dock's icon bounces once (the Mac), or the task bar's
            // button flashes until the window's in front (Windows). Not on
            // Linux: GNOME answers it with a "SandHouse is ready" notice of
            // its own.
            #[cfg(not(target_os = "linux"))]
            if !focused {
                use dioxus::desktop::tao::window::UserAttentionType;
                window.window.request_user_attention(Some(UserAttentionType::Informational));
            }
        }
    }

    /// Everything while the window's in the background; in front, only
    /// what's about another page.
    fn worth_showing(focused: bool, notice: &PushNotice) -> bool {
        !(focused && super::showing(&notice.path))
    }

    /// The most shown from one check. More than that (back from a
    /// meeting, or after a while offline) shows the first few and one
    /// that counts the rest, rather than a stack of them.
    const AT_ONCE: usize = 3;

    /// What to show of `new`, oldest first: all of it, or the first
    /// `AT_ONCE - 1` and one for the rest, which opens Messages if they're
    /// all messages, or else the inbox.
    pub(super) fn at_once(mut new: Vec<PushNotice>) -> Vec<PushNotice> {
        if new.len() <= AT_ONCE {
            return new;
        }
        let rest = new.split_off(AT_ONCE - 1);
        let messages = crate::Route::Inbox {}.to_string();
        let all_messages = rest.iter().all(|notice| notice.path.starts_with(&format!("{messages}/")));
        let (path, place) =
            if all_messages { (messages, "Messages") } else { (crate::Route::InboxPage {}.to_string(), "your inbox") };
        let last = rest.last().map_or(0, |notice| notice.id);
        new.push(PushNotice {
            id: last,
            title: format!("{} more", rest.len()),
            body: format!("See them in {place}."),
            path,
            thread: "sandhouse.more".to_owned(),
        });
        new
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

/// A filled circle `size` pixels across, as RGBA, for the Windows task
/// bar's dot: the unread red, with a white ring so it shows on any icon.
#[cfg(any(all(feature = "desktop", target_os = "windows"), test))]
fn dot(size: u32) -> Vec<u8> {
    const RED: [u8; 3] = [0xe5, 0x48, 0x4d];
    let center = size as f32 / 2.0;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - center, y as f32 + 0.5 - center);
            let distance = (dx * dx + dy * dy).sqrt();
            // Antialiased edges: how much of the pixel is inside.
            let inside = |radius: f32| (radius - distance + 0.5).clamp(0.0, 1.0);
            let (ring, fill) = (inside(center), inside(center - 1.5));
            let [r, g, b] = RED.map(|c| (f32::from(c) * fill + 255.0 * (1.0 - fill)) as u8);
            pixels.extend([r, g, b, (ring * 255.0) as u8]);
        }
    }
    pixels
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
    use models::push::PushNotice;

    use super::desktop::at_once;

    fn notice(id: i64, path: &str) -> PushNotice {
        PushNotice { id, title: format!("n{id}"), body: String::new(), path: path.to_owned(), thread: String::new() }
    }

    #[test]
    fn the_dot_is_round() {
        let dot = super::dot(16);
        assert_eq!(dot.len(), 16 * 16 * 4);
        let alpha = |x: usize, y: usize| dot[(y * 16 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(8, 8), 255);
        assert_eq!(&dot[(8 * 16 + 8) * 4..][..3], &[0xe5, 0x48, 0x4d]);
    }

    #[test]
    fn a_few_show_as_they_are() {
        let few = vec![notice(1, "/messages/a"), notice(2, "/boards/x"), notice(3, "/messages/b")];
        assert_eq!(at_once(few.clone()), few);
    }

    #[test]
    fn a_burst_shows_two_and_counts_the_rest() {
        let burst: Vec<_> = (1..=6).map(|id| notice(id, "/messages/a")).collect();
        let shown = at_once(burst);
        assert_eq!(shown.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 2, 6]);
        assert_eq!(shown[2].title, "4 more");
        assert_eq!(shown[2].path, "/messages");

        let mixed =
            vec![notice(1, "/messages/a"), notice(2, "/messages/b"), notice(3, "/messages/c"), notice(4, "/boards/x")];
        let shown = at_once(mixed);
        assert_eq!(shown[2].title, "2 more");
        assert_eq!(shown[2].path, "/inbox");
    }
}
