//! Notifications on Linux: the desktop's notification service (GNOME's,
//! KDE's, mako, dunst…), over D-Bus with notify-rust. Each waits on its own
//! thread for a click ("default", the action most servers send for a click
//! on the body), which goes to its page; past `MAX_WAITING` of those, new
//! ones are shown without waiting, and clicking one opens the app from its
//! desktop entry (which `native::instance` turns into showing this one).
//!
//! And the count on the app's icon: Unity's launcher entry signal, which
//! KDE's task manager, Ubuntu's dock and Dash to Dock read.

use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

use dioxus::logger::tracing;
use models::push::PushNotice;
use notify_rust::{Hint, Notification};
use zbus::zvariant::Value;

/// The desktop entry the app is installed with (build/linux/).
const DESKTOP_ENTRY: &str = "sandhouse";

/// How many threads may wait for a click at once. A notification server
/// that keeps them (GNOME's list) holds each until it's dismissed.
const MAX_WAITING: usize = 8;
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// One of the `MAX_WAITING` places, given back when dropped, so a panic
/// while waiting doesn't keep it.
struct Waiting;

impl Waiting {
    /// A place, if one's free.
    fn take() -> Option<Self> {
        WAITING
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |taken| (taken < MAX_WAITING).then_some(taken + 1))
            .ok()
            .map(|_| Waiting)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn show(notice: &PushNotice) {
    let notice = notice.clone();
    // notify-rust blocks on D-Bus, and the click can come any time later.
    std::thread::spawn(move || {
        let waiting = Waiting::take();
        let wait = waiting.is_some();
        let mut notification = Notification::new();
        notification
            .appname("SandHouse")
            .summary(&notice.title)
            .body(&escape(&notice.body))
            .icon(DESKTOP_ENTRY)
            .hint(Hint::Category("im.received".to_owned()))
            .hint(Hint::DesktopEntry(DESKTOP_ENTRY.to_owned()));
        if wait {
            notification.action("default", "Open");
        }
        match notification.show() {
            Ok(handle) if wait => handle.wait_for_action(|action| {
                if action == "default" {
                    super::clicked(notice.path.clone());
                }
            }),
            Ok(_) => {}
            Err(err) => tracing::warn!("showing a notification: {err}"),
        }
        drop(waiting);
    });
}

/// The body is markup to most servers: what people wrote stays text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The count on the app's icon; 0 takes it away. Sent from a thread of its
/// own, in order, the latest of a quick run only.
pub fn set_badge(count: i64) {
    static BADGE: LazyLock<Option<mpsc::Sender<i64>>> = LazyLock::new(|| {
        let (send, receive) = mpsc::channel::<i64>();
        std::thread::Builder::new()
            .name("sandhouse-badge".into())
            .spawn(move || {
                let Ok(bus) = zbus::blocking::Connection::session() else { return };
                let mut sent = None;
                while let Ok(mut count) = receive.recv() {
                    while let Ok(newer) = receive.try_recv() {
                        count = newer;
                    }
                    if sent == Some(count) {
                        continue;
                    }
                    sent = Some(count);
                    let properties = HashMap::from([
                        ("count", Value::from(count.max(0))),
                        ("count-visible", Value::from(count > 0)),
                    ]);
                    let body = (format!("application://{DESKTOP_ENTRY}.desktop"), properties);
                    let emitted = bus.emit_signal(
                        None::<&str>,
                        "/com/canonical/unity/launcherentry/sandhouse",
                        "com.canonical.Unity.LauncherEntry",
                        "Update",
                        &body,
                    );
                    if let Err(err) = emitted {
                        tracing::warn!("setting the icon's count: {err}");
                    }
                }
            })
            .ok()?;
        Some(send)
    });
    if let Some(badge) = BADGE.as_ref() {
        let _ = badge.send(count);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn bodies_are_text_not_markup() {
        assert_eq!(super::escape("<b>hi</b> & bye"), "&lt;b&gt;hi&lt;/b&gt; &amp; bye");
    }
}
