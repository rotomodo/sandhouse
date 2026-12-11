//! The page's process on iOS: when it dies, the app ends, so the next open
//! starts afresh instead of on a black screen.
//!
//! WebKit draws the page in a process of its own, which iOS kills when it
//! wants the memory back, most often while the app sits suspended in the
//! background. The web view is then empty (black), and stays so: wry's
//! navigation delegate answers `webViewWebContentProcessDidTerminate:`
//! (which stops WebKit reloading by itself) but only calls a handler
//! Dioxus never sets. A reload wouldn't help either: Dioxus sends a page
//! its whole DOM once, at the first `initialize`, so a reloaded page stays
//! empty, its interpreter missing every element and template the app
//! already sent. Nothing short of a new VirtualDom draws it again, and iOS
//! gives an app no way to start itself over, so the app exits: opening it
//! again is a fresh launch, as after iOS ends a suspended app itself.
//!
//! The delegate method is replaced at the class wry made for it, as
//! `notify::apple` adds methods to tao's app delegate.

use dioxus::logger::tracing;
use dioxus::prelude::*;
use objc2::{
    MainThreadMarker, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_ui_kit::{UIApplication, UIApplicationState};

use super::platform::{self, wry::WebViewExtIOS};

/// Ends the app when its page's process dies, once. At the app's root.
pub fn use_exit_when_page_dies() {
    use_hook(|| {
        if let Err(err) = start() {
            tracing::warn!("watching the page's process: {err}");
        }
    });
}

fn start() -> Result<(), &'static str> {
    MainThreadMarker::new().ok_or("not on the main thread")?;
    let webview = platform::window().webview.webview();
    // SAFETY: on the main thread (checked above), WKWebView's
    // `navigationDelegate` takes nothing and returns an object or nil.
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*webview, navigationDelegate] };
    let delegate = delegate.ok_or("the web view has no navigation delegate")?;
    let class = delegate.class() as *const AnyClass as *mut AnyClass;
    // SAFETY: `Imp` is a function pointer of the same size and ABI
    // ("C-unwind"); the runtime calls it with the arguments the type string
    // below gives, which are the ones `died` takes.
    let imp: Imp = unsafe { std::mem::transmute(died as unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject)) };
    // SAFETY: `class` is wry's delegate class, registered for the process's
    // life, and replacing a method of a registered class is allowed (all
    // its instances are wry's delegates, each wanting the same). "v@:@"
    // (no return; self, _cmd and the web view) is the protocol method's
    // signature, matches `died`, and is a static C string. Replacing
    // again (a second call) is harmless.
    unsafe {
        objc2::ffi::class_replaceMethod(class, sel!(webViewWebContentProcessDidTerminate:), imp, c"v@:@".as_ptr());
    }
    Ok(())
}

/// WebKit's word that the page's process is gone: the app ends.
unsafe extern "C-unwind" fn died(_this: &AnyObject, _cmd: Sel, _webview: &AnyObject) {
    // WebKit calls its delegate on the main thread.
    let state = MainThreadMarker::new().map(|mtm| UIApplication::sharedApplication(mtm).applicationState());
    let seen = state.is_some_and(|state| state != UIApplicationState::Background);
    tracing::warn!("the page's process ended (app in front: {seen}); exiting, to start afresh when opened");
    // As on `LoopDestroyed` (main.rs): leave without dropping the window.
    std::process::exit(0);
}
