//! The keyboard on iOS: the web view is made as tall as the space above it.
//!
//! Left alone, the web view keeps its full height under the keyboard, and
//! WebKit slides the visible part over the page instead, so the sticky
//! header and the status bar's strip go up under the status bar while
//! you type. Shrinking the web view instead makes the page itself that
//! tall: `100dvh`, fixed and sticky things all fit above the keyboard,
//! nothing slides, and the page scrolls as it always does. (Capacitor's
//! "native" keyboard resize, which does the same.)
//!
//! It changes when the keyboard says it's about to move
//! (`UIKeyboardWillChangeFrameNotification`): coming up, the page shrinks
//! as it starts, and what it leaves bare is the page's own color until the
//! keyboard slides over it; going down, the page grows back under it.

use std::{cell::RefCell, ptr::NonNull};

use block2::RcBlock;
use dioxus::logger::tracing;
use dioxus::prelude::*;
use objc2::{
    MainThreadMarker, Message, msg_send,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_core_foundation::{CGFloat, CGRect, CGSize};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSValue};
use objc2_ui_kit::{
    NSValueUIGeometryExtensions, UIColor, UIKeyboardFrameEndUserInfoKey, UIKeyboardWillChangeFrameNotification, UIView,
};

use super::platform::{self, wry::WebViewExtIOS};

/// The web view (the latest window's: `scenes`), and the observer keeping it
/// fitted, for the app's life.
type Fitted = (Retained<UIView>, Retained<ProtocolObject<dyn NSObjectProtocol>>);

thread_local! {
    static FITTED: RefCell<Option<Fitted>> = const { RefCell::new(None) };
}

/// Starts fitting the window's web view above the keyboard. At the app's root.
pub fn use_fit_above_keyboard() {
    use_hook(|| {
        if let Err(err) = start() {
            tracing::warn!("fitting the page above the keyboard: {err}");
        }
    });
}

fn start() -> Result<(), &'static str> {
    MainThreadMarker::new().ok_or("not on the main thread")?;
    let webview = platform::window().webview.webview();
    let view: &UIView = &webview;
    let view = view.retain();
    // A new window: the observer there is fits its web view from now on.
    let observed = FITTED.with_borrow_mut(|fitted| match fitted {
        Some((old, _)) => {
            *old = view.clone();
            true
        }
        None => false,
    });
    if observed {
        return Ok(());
    }

    // Captures nothing: the web view is read from `FITTED`, on the main
    // thread, where UIKit posts the keyboard's notifications.
    let on_change = RcBlock::new(|note: NonNull<NSNotification>| {
        // SAFETY: UIKit hands the block a live notification for the call.
        let note = unsafe { note.as_ref() };
        FITTED.with_borrow(|fitted| {
            if let Some((view, _)) = fitted {
                fit(view, note);
            }
        });
    });
    // SAFETY: the name is UIKit's own constant. With no queue the block
    // runs on the thread that posts, the main one for the keyboard, and it
    // captures nothing that isn't safe to send.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(UIKeyboardWillChangeFrameNotification),
            None,
            None,
            &on_change,
        )
    };
    FITTED.set(Some((view, observer)));
    Ok(())
}

/// Makes the web view reach down to the keyboard's top edge, or the
/// bottom of its parent with no keyboard.
fn fit(view: &UIView, note: &NSNotification) {
    let Some(parent) = view.superview() else { return };
    // SAFETY: UIKit's constant, read.
    let key = unsafe { UIKeyboardFrameEndUserInfoKey };
    let Some(keyboard) = note
        .userInfo()
        .and_then(|info| info.objectForKey(key))
        .and_then(|value| value.downcast::<NSValue>().ok())
        // SAFETY: the keyboard's end frame is an NSValue holding a CGRect.
        .map(|value| unsafe { value.CGRectValue() })
    else {
        return;
    };
    let bounds = parent.bounds();
    // The frame is in the screen's points; nil converts from the window's,
    // which are the same for an app's full-screen window.
    let cover = covered(bounds, parent.convertRect_fromView(keyboard, None));
    let frame = CGRect::new(bounds.origin, CGSize::new(bounds.size.width, bounds.size.height - cover));
    if frame == view.frame() {
        return;
    }
    if cover > 0.0
        && let Some(color) = page_color(view)
    {
        parent.setBackgroundColor(Some(&color));
    }
    view.setFrame(frame);
}

/// How much of `bounds`' bottom the keyboard covers. None when it's going
/// off the bottom, or isn't docked to it (an iPad's floating or split
/// keyboard, which the page carries on under).
fn covered(bounds: CGRect, keyboard: CGRect) -> CGFloat {
    let bottom = bounds.origin.y + bounds.size.height;
    let docked = keyboard.size.height > 0.0 && keyboard.origin.y + keyboard.size.height >= bottom - 1.0;
    if !docked {
        return 0.0;
    }
    (bottom - keyboard.origin.y).clamp(0.0, bounds.size.height)
}

/// The page's background color (`underPageBackgroundColor`, iOS 15+), for
/// the strip the page leaves as it shrinks before the keyboard covers it.
fn page_color(view: &UIView) -> Option<Retained<UIColor>> {
    if !view.respondsToSelector(sel!(underPageBackgroundColor)) {
        return None;
    }
    // SAFETY: the view is a WKWebView, which answers this on iOS 15 and
    // later (checked above) with a UIColor.
    unsafe { msg_send![view, underPageBackgroundColor] }
}
