//! Notifications on Linux: the desktop's notification service (GNOME's,
//! KDE's, mako, dunst…), over D-Bus with notify-rust. Each waits on its own
//! thread for a click ("default", the action most servers send for a click
//! on the body), which goes to its page.

use models::push::PushNotice;
use notify_rust::{Hint, Notification};

pub fn show(notice: &PushNotice) {
    let notice = notice.clone();
    // notify-rust blocks on D-Bus, and the click can come any time later.
    std::thread::spawn(move || {
        let shown = Notification::new()
            .appname("SandHouse")
            .summary(&notice.title)
            .body(&escape(&notice.body))
            .icon("sandhouse")
            .action("default", "Open")
            .hint(Hint::Category("im.received".to_owned()))
            .hint(Hint::DesktopEntry("sandhouse".to_owned()))
            .show();
        match shown {
            Ok(handle) => handle.wait_for_action(|action| {
                if action == "default" {
                    super::clicked(notice.path.clone());
                }
            }),
            Err(err) => eprintln!("sandhouse: showing a notification: {err}"),
        }
    });
}

/// The body is markup to most servers: what people wrote stays text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn bodies_are_text_not_markup() {
        assert_eq!(super::escape("<b>hi</b> & bye"), "&lt;b&gt;hi&lt;/b&gt; &amp; bye");
    }
}
