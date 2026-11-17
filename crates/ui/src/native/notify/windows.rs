//! Notifications on Windows: WinRT toasts, under the app's own name.
//!
//! A toast names the app it's from by an AppUserModelID. A packaged app
//! has one; ours, installed by NSIS or MSI, registers its own under the
//! current user (`HKCU\Software\Classes\AppUserModelId\app.sandhouse`,
//! with the name Windows shows) before the first one. Clicking a toast
//! while the app runs comes back through `on_activated`.
//!
//! What's waiting shows as a dot on the task bar's button (its overlay
//! icon): Windows has no number for an app that isn't packaged.

use std::sync::OnceLock;

use dioxus::logger::tracing;
use models::push::PushNotice;
use tauri_winrt_notification::Toast;

/// Ours: the bundle id, as on the other platforms.
const APP_ID: &str = "app.sandhouse";

/// Registers the app's id once; false if Windows wouldn't have it.
pub fn ready() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| match register() {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!("registering for notifications: {err}");
            false
        }
    })
}

fn register() -> windows_registry::Result<()> {
    let key = windows_registry::CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    key.set_string("DisplayName", "SandHouse")?;
    // The installed app's own icon, next to it.
    if let Some(icon) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("icon.ico")))
        && icon.exists()
    {
        key.set_string("IconUri", icon.to_string_lossy().as_ref())?;
    }
    Ok(())
}

pub fn show(notice: &PushNotice) {
    let path = notice.path.clone();
    let shown = Toast::new(APP_ID)
        .title(&notice.title)
        .text1(&notice.body)
        .on_activated(move |_action| {
            super::clicked(path.clone());
            Ok(())
        })
        .show();
    if let Err(err) = shown {
        tracing::warn!("showing a notification: {err}");
    }
}

/// A dot on the task bar's button while anything's waiting.
pub fn set_badge(count: i64) {
    use dioxus::desktop::{
        DesktopContext,
        tao::{platform::windows::WindowExtWindows, window::Icon},
    };
    use dioxus::prelude::try_consume_context;

    let Some(desktop) = try_consume_context::<DesktopContext>() else { return };
    let icon = (count > 0).then(|| Icon::from_rgba(super::dot(DOT), DOT, DOT).ok()).flatten();
    desktop.window.set_overlay_icon(icon.as_ref());
}

/// The overlay icon's size: Windows shows it at 16 by 16.
const DOT: u32 = 16;
