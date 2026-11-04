//! The app's icon on the home screen, which people can change in
//! Preferences → App icon (iOS only: macOS, Windows and Linux have no way to
//! change an installed app's icon without breaking its signature).
//!
//! The icons are in the app's asset catalog (`build/ios/Assets.xcassets`,
//! rendered by `build/ios/icon.sh`), which `build/ios/release.sh` compiles
//! and lists in the Info.plist. `ICONS` has to match `icon.sh`'s list:
//! UIKit refuses a name the Info.plist doesn't have.

#[cfg(target_os = "ios")]
pub use ios::{current, set};

/// One of the icons, as the picker shows it.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub struct AppIcon {
    /// Its name in the Info.plist; `None` for the default (`AppIcon`).
    pub name: Option<&'static str>,
    pub label: &'static str,
    /// The ant's color and the background's, for the picker's preview.
    pub ant: &'static str,
    pub background: &'static str,
}

/// The default first. The brand's colors (`brand/logo-*.svg`).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub static ICONS: [AppIcon; 5] = [
    AppIcon { name: None, label: "White on black", ant: "#ffffff", background: "#1b1c1f" },
    AppIcon { name: Some("AppIcon-BrownOnWhite"), label: "Brown on white", ant: "#5b3a1f", background: "#ffffff" },
    AppIcon { name: Some("AppIcon-BrownOnSand"), label: "Brown on sand", ant: "#5b3a1f", background: "#c9a227" },
    AppIcon { name: Some("AppIcon-BlackOnWhite"), label: "Black on white", ant: "#1b1c1f", background: "#ffffff" },
    AppIcon { name: Some("AppIcon-BlackOnBlue"), label: "Black on blue", ant: "#1b1c1f", background: "#2893cc" },
];

/// UIKit's side: which icon is on, and switching.
#[cfg(target_os = "ios")]
mod ios {
    use std::cell::Cell;

    use block2::RcBlock;
    use futures_channel::oneshot;
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSError, NSString};
    use objc2_ui_kit::UIApplication;

    /// The icon in use: `None` for the default.
    pub fn current() -> Option<String> {
        let mtm = MainThreadMarker::new()?;
        UIApplication::sharedApplication(mtm).alternateIconName().map(|name| name.to_string())
    }

    /// Switches to icon `name` (`None`: the default). iOS then says so itself,
    /// in an alert of its own.
    pub async fn set(name: Option<&str>) -> Result<(), String> {
        // Dioxus runs the UI and its tasks on the main thread, as UIKit wants.
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let app = UIApplication::sharedApplication(mtm);
        if !app.supportsAlternateIcons() {
            return Err("this device can't change the app's icon".to_owned());
        }

        let (sender, receiver) = oneshot::channel();
        let sender = Cell::new(Some(sender));
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: UIKit passes nil or a live NSError.
            let result = match unsafe { error.as_ref() } {
                None => Ok(()),
                Some(error) => Err(error.localizedDescription().to_string()),
            };
            if let Some(sender) = sender.take() {
                let _ = sender.send(result);
            }
        });
        let name = name.map(NSString::from_str);
        app.setAlternateIconName_completionHandler(name.as_deref(), Some(&done));
        receiver.await.unwrap_or_else(|_| Err("iOS never answered".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::ICONS;

    /// `build/ios/icon.sh` renders each of these; a name it doesn't have
    /// would fail only on a phone.
    #[test]
    fn every_icon_is_rendered() {
        let script = include_str!("../../../../build/ios/icon.sh");
        assert_eq!(ICONS[0].name, None);
        for icon in &ICONS[1..] {
            let name = icon.name.unwrap();
            let line = format!("\"{name} ");
            assert!(script.contains(&line), "{name} isn't in build/ios/icon.sh");
        }
    }
}
