//! The iOS app's window, opened again when iOS has thrown it away.
//!
//! A window on iOS shows in a scene, and iOS disconnects the scene of an
//! app left in the background to get its memory back, keeping the process.
//! Opening the app then connects a new scene, which wants a new window:
//! tao says so (`Event::SceneRequested`), but Dioxus only ever opens the
//! one it launched with, so the app came back with no window at all, a
//! blank screen until a force quit.
//!
//! So the app is launched without Dioxus's own window (`config`), and its
//! root (`Windows`) renders one, replaced by another whenever `reopen` is
//! called: for a new scene, and when the page's process has died
//! (`page_process`). The new window starts at the app's first screen, as a
//! launch does; what's kept outside the page (the session, the device's
//! documents) carries over.

use dioxus::mobile::{Config, Window, tao::event::Event};
use dioxus::prelude::*;
use tokio::sync::Notify;

use crate::App;

/// Woken for each window wanted. One waiting is enough: however many times
/// it's asked for, there's one window.
static WANTED: Notify = Notify::const_new();

/// Has the app's window replaced with a new one.
pub fn reopen() {
    WANTED.notify_one();
}

/// The iOS app's launch config, to launch `Windows` with.
///
/// It exits as soon as iOS terminates the app. tao (0.37) then sends
/// `LoopDestroyed` and drops the event handler, which holds the VirtualDom
/// and so the window. The window's `Drop` asks UIKit to destroy its scene,
/// UIKit calls back into tao's already `Terminated` event loop, and tao
/// panics inside an Objective-C callback, which aborts: a crash report for
/// every termination (App Review rejected 0.5.7 for it). The process is
/// ending anyway, so it leaves before that drop.
pub fn config() -> Config {
    Config::new()
        // `Windows` renders the window.
        .with_headless_root(true)
        // With its scene gone the app has no window until the next one.
        .with_exits_when_last_window_closes(false)
        .with_custom_event_handler(|event, _| match event {
            Event::LoopDestroyed => std::process::exit(0),
            // Never for the first scene, which the first window is in.
            #[cfg(target_os = "ios")]
            Event::SceneRequested { .. } => reopen(),
            _ => {}
        })
}

/// The app, in its window. The root of the iOS app.
#[component]
pub fn Windows() -> Element {
    let mut opened = use_signal(|| 0u32);
    use_future(move || async move {
        loop {
            WANTED.notified().await;
            opened += 1;
        }
    });
    // A list of one, so a new key is a new window, not the old one updated.
    rsx! {
        for id in [opened()] {
            Window { key: "{id}", InWindow {} }
        }
    }
}

#[component]
fn InWindow() -> Element {
    #[cfg(target_os = "ios")]
    use_leave_scene();
    // The hidden element is for its handler: when the system takes a window,
    // Dioxus (0.8.0-alpha.4) forgets its render target unless something in
    // it has one, then panics unmounting what was there.
    rsx! {
        App {}
        div { hidden: true, onclick: |_| {} }
    }
}

/// Takes the window out of its scene once the app in it is gone. tao asks
/// iOS to destroy the scene of a last window it drops, which would close
/// the app under the window replacing it; and the new window goes to a
/// scene with none.
#[cfg(target_os = "ios")]
fn use_leave_scene() {
    use dioxus::mobile::tao::platform::ios::WindowExtIOS;
    use objc2_ui_kit::UIWindow;

    let window = use_hook(|| dioxus::mobile::window().window.clone());
    use_drop(move || {
        // SAFETY: tao's `ui_window` is its live UIWindow, which `window`
        // keeps, and components are dropped on the main thread.
        let window = unsafe { &*window.ui_window().cast::<UIWindow>() };
        window.setHidden(true);
        window.setWindowScene(None);
    });
}
