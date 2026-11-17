//! The system's own share UI, for `components::share`: UIKit's share sheet
//! (`UIActivityViewController`) on iOS, AppKit's share menu
//! (`NSSharingServicePicker`) on the Mac. Both are handed the link alone,
//! as an `NSURL`: the receiving app (Messages, Mail, Notes…) makes its own
//! preview from the page, which has the board's name and picture.
//!
//! On iOS it also shares downloaded files (`show_file`).
//!
//! `rect` is where the button is in the web view, in its points (CSS
//! pixels): the Mac's menu opens under it, and an iPad's sheet points at
//! it. `None` centers it.

use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSString, NSURL};

#[cfg(target_os = "macos")]
use super::platform;

/// The link, as the one item to share.
fn items(url: &str) -> Result<Retained<NSArray<AnyObject>>, String> {
    let link = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(|| format!("not a link: {url}"))?;
    Ok(one(link))
}

fn one(link: Retained<NSURL>) -> Retained<NSArray<AnyObject>> {
    let link: Retained<AnyObject> = Retained::into_super(Retained::into_super(link));
    NSArray::from_retained_slice(&[link])
}

#[cfg(target_os = "ios")]
pub fn show(url: &str, _title: &str, rect: Option<[f64; 4]>) -> Result<(), String> {
    present(items(url)?, rect)
}

/// A file on the device, as the one item: Save to Files, AirDrop, Mail and
/// the rest (`native::download`).
#[cfg(target_os = "ios")]
pub fn show_file(path: &std::path::Path, rect: Option<[f64; 4]>) -> Result<(), String> {
    let path = path.to_str().ok_or("not a path")?;
    present(one(NSURL::fileURLWithPath(&NSString::from_str(path))), rect)
}

#[cfg(target_os = "ios")]
fn present(items: Retained<NSArray<AnyObject>>, rect: Option<[f64; 4]>) -> Result<(), String> {
    use objc2::MainThreadOnly;
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_ui_kit::{UIActivityViewController, UIViewController, UIWindow};

    // Dioxus runs the UI and its tasks on the main thread, as UIKit wants.
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    // SAFETY: a freshly allocated controller, initialized once, on the main
    // thread (`mtm`); `items` holds NSURLs, which it can share.
    let sheet = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            UIActivityViewController::alloc(mtm),
            &items,
            None,
        )
    };

    let window = super::apple::window().ok_or("no window")?.downcast::<UIWindow>().map_err(|_| "not a UIWindow")?;
    // Over whatever's showing already (the keyboard's accessory, say).
    let mut over: Retained<UIViewController> = window.rootViewController().ok_or("no view controller")?;
    while let Some(next) = over.presentedViewController() {
        over = next;
    }

    // iPads show it as a popover, which needs something to point at;
    // iPhones show a sheet from the bottom and ignore this.
    if let Some(popover) = sheet.popoverPresentationController() {
        let view = over.view();
        let at = match (rect, &view) {
            (Some([x, y, width, height]), _) => CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)),
            (None, Some(view)) => {
                let bounds = view.bounds();
                CGRect::new(CGPoint::new(bounds.size.width / 2.0, bounds.size.height / 2.0), CGSize::new(0.0, 0.0))
            }
            (None, None) => CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0)),
        };
        popover.setSourceView(view.as_deref());
        popover.setSourceRect(at);
    }
    over.presentViewController_animated_completion(&sheet, true, None);
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn show(url: &str, _title: &str, rect: Option<[f64; 4]>) -> Result<(), String> {
    use std::cell::RefCell;

    use objc2::AnyThread;
    use objc2_app_kit::{NSSharingServicePicker, NSView};
    use objc2_foundation::{NSPoint, NSRect, NSRectEdge, NSSize};
    use platform::wry::WebViewExtMacOS;

    thread_local! {
        /// The menu that's open: AppKit doesn't keep it alive itself.
        static OPEN: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
    }

    // Dioxus runs the UI and its tasks on the main thread, as AppKit wants.
    MainThreadMarker::new().ok_or("not on the main thread")?;
    let items = items(url)?;
    // SAFETY: a freshly allocated picker, initialized once; `items` holds an
    // NSURL, which it can share.
    let picker = unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };

    let webview = platform::window().webview.webview();
    let view: &NSView = &webview;
    let bounds = view.bounds();
    let flipped = view.isFlipped();
    let at = match rect {
        // Web pages count down from the top; an unflipped view, up from the
        // bottom.
        Some([x, y, width, height]) => {
            let y = if flipped { y } else { bounds.size.height - y - height };
            NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
        }
        None => NSRect::new(NSPoint::new(bounds.size.width / 2.0, bounds.size.height / 2.0), NSSize::new(0.0, 0.0)),
    };
    // Under the button: its bottom edge, whichever way the view counts.
    let below = if flipped { NSRectEdge::MaxY } else { NSRectEdge::MinY };
    picker.showRelativeToRect_ofView_preferredEdge(at, view, below);
    OPEN.with(|open| open.replace(Some(picker)));
    Ok(())
}
