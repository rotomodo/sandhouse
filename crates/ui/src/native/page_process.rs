//! The page's process on iOS: when it dies, the app's window is replaced
//! with a new one, instead of staying black.
//!
//! WebKit draws the page in a process of its own, which iOS kills when it
//! wants the memory back, most often while the app sits suspended in the
//! background; the app hears of it as it's opened again. The web view is
//! then empty (black), and stays so: wry's navigation delegate answers
//! `webViewWebContentProcessDidTerminate:` (which stops WebKit reloading by
//! itself) but only calls a handler Dioxus never sets. A reload wouldn't
//! help either: Dioxus sends a page its whole DOM once, at the first
//! `initialize`, so a reloaded page stays empty, its interpreter missing
//! every element and template the app already sent.
//!
//! A new window has a new page, sent everything (`scenes`). The old one has
//! to go first: Dioxus renders nothing more, anywhere, while a page hasn't
//! said it applied its last changes, which a dead one never does. Dioxus
//! lets go of a window at once only when the system says it's gone, so its
//! scene's delegate is told what iOS tells it of a scene it disconnects.
//!
//! The delegate method is replaced at the class wry made for it, as
//! `notify::apple` adds methods to tao's app delegate.

use dioxus::logger::tracing;
use dioxus::prelude::*;
use objc2::{
    MainThreadMarker, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, NSObjectProtocol, Sel},
    sel,
};
use objc2_ui_kit::{UISceneDelegate, UIView};

use super::{
    platform::{self, wry::WebViewExtIOS},
    scenes,
};

/// Opens a new window when this one's page dies. At the app's root.
pub fn use_reopen_when_page_dies() {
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

/// WebKit's word that the page's process is gone: a new window.
unsafe extern "C-unwind" fn died(_this: &AnyObject, _cmd: Sel, webview: &AnyObject) {
    tracing::warn!("the page's process ended; opening a new window");
    // SAFETY: WebKit passes the web view that died, a WKWebView, which is
    // a UIView.
    let view = unsafe { &*std::ptr::from_ref(webview).cast::<UIView>() };
    if drop_window(view).is_none() {
        // Not in a scene of tao's: a fresh launch is what's left. As on
        // `LoopDestroyed` (`scenes`), leave without dropping the window.
        std::process::exit(0);
    }
    scenes::reopen();
}

/// Has tao tell Dioxus that `view`'s window is gone. `None` if it's not in
/// a scene with a delegate that can.
fn drop_window(view: &UIView) -> Option<()> {
    let scene = view.window()?.windowScene()?;
    let delegate = scene.delegate()?;
    if !delegate.respondsToSelector(sel!(sceneDidDisconnect:)) {
        return None;
    }
    delegate.sceneDidDisconnect(&scene);
    Some(())
}
