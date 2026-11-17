//! The iOS app's sign-in sheet for Google (`browser_sign_in`):
//! `ASWebAuthenticationSession`, the system's own sheet over the app. It
//! shares Safari's cookies (someone signed in to Google there needn't
//! again), which is why Google allows it where it refuses web views, and it
//! closes itself on the redirect to the app's scheme
//! (`backend::auth::app_sign_in::APP_CALLBACK`), handing over the address.
//! Only the session the app started gets that redirect, so no other app
//! can catch it.

#![allow(deprecated)] // initWithURL:callbackURLScheme: is iOS 12's; its successor needs iOS 17.4.

use std::{io, sync::Mutex};

use block2::RcBlock;
use futures_channel::oneshot;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, ProtocolObject},
};
use objc2_authentication_services::{
    ASPresentationAnchor, ASWebAuthenticationPresentationContextProviding, ASWebAuthenticationSession,
    ASWebAuthenticationSessionErrorCode, ASWebAuthenticationSessionErrorDomain,
};
use objc2_foundation::{NSError, NSObjectProtocol, NSString, NSURL};

use super::apple::window;

/// The app's scheme, without `://`.
const SCHEME: &str = "app.sandhouse";

/// Opens `url` in the sheet and waits: the address it came back to, or
/// `None` if the person closed it first.
pub async fn sign_in(url: &str) -> io::Result<Option<String>> {
    let mtm = MainThreadMarker::new().ok_or_else(|| io::Error::other("not on the main thread"))?;
    let start = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(|| io::Error::other("not a URL"))?;
    let (sender, receiver) = oneshot::channel::<io::Result<Option<String>>>();
    // The session may call this block off the main thread, so what it
    // captures has to be Send + Sync: the sender, in a Mutex so the `Fn`
    // block can take it out the once (as `notify::apple::ask` does).
    let sender = Mutex::new(Some(sender));
    let done = RcBlock::new(move |back: *mut NSURL, error: *mut NSError| {
        // SAFETY: each is null or points to an object the session keeps
        // alive for the length of this call.
        let (back, error) = unsafe { (back.as_ref(), error.as_ref()) };
        let answer = match (back, error) {
            (Some(back), _) => Ok(back.absoluteString().map(|text| text.to_string())),
            (None, Some(error))
                // SAFETY: an immutable NSString static the framework defines.
                if unsafe { &*error.domain() == ASWebAuthenticationSessionErrorDomain }
                    && error.code() == ASWebAuthenticationSessionErrorCode::CanceledLogin.0 =>
            {
                Ok(None)
            }
            (None, Some(error)) => Err(io::Error::other(error.localizedDescription().to_string())),
            (None, None) => Ok(None),
        };
        let sender = sender.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(sender) = sender {
            let _ = sender.send(answer);
        }
    });

    // Found now, in Dioxus' task, rather than when the session asks for it
    // from its callback, where a failure couldn't unwind.
    let window = window().ok_or_else(|| io::Error::other("no window to show the sheet over"))?;
    let anchor = Anchor::new(mtm, window);
    // SAFETY: a freshly allocated session, initialized once; `done` is a
    // block of the type the method expects, which the session copies.
    let session = unsafe {
        ASWebAuthenticationSession::initWithURL_callbackURLScheme_completionHandler(
            ASWebAuthenticationSession::alloc(),
            &start,
            Some(&NSString::from_str(SCHEME)),
            RcBlock::as_ptr(&done),
        )
    };
    // SAFETY: the property is weak, and `anchor` lives until the session
    // has answered (dropped below), so it never calls a freed object.
    unsafe { session.setPresentationContextProvider(Some(ProtocolObject::from_ref(&*anchor))) };
    // Safari's cookies: signed in to Google there, signed in here.
    // SAFETY: a plain flag, set before `start` as the property requires.
    unsafe { session.setPrefersEphemeralWebBrowserSession(false) };
    // SAFETY: on the main thread (`mtm`), with the anchor provider set.
    if !unsafe { session.start() } {
        return Err(io::Error::other("the sign-in sheet didn't open"));
    }
    // The session holds the provider weakly: both live here until it's done.
    let answer = receiver.await.unwrap_or(Ok(None));
    drop((session, anchor, done));
    answer
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Anchor doesn't
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SandHouseWebAuthAnchor"]
    #[ivars = Retained<NSObject>]
    struct Anchor;

    // SAFETY: NSObjectProtocol has no requirements of its own, and NSObject
    // already implements it.
    unsafe impl NSObjectProtocol for Anchor {}

    // SAFETY: the method below has the protocol's selector and the argument
    // and return types its declaration gives it.
    unsafe impl ASWebAuthenticationPresentationContextProviding for Anchor {
        /// The app's window, for the sheet to show over. Can't fail: an
        /// Objective-C callback mustn't panic.
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, _session: &ASWebAuthenticationSession) -> Retained<ASPresentationAnchor> {
            self.ivars().clone()
        }
    }
);

impl Anchor {
    fn new(mtm: MainThreadMarker, window: Retained<NSObject>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(window);
        // SAFETY: `this` is freshly allocated with its ivars set, and
        // NSObject's `init` takes nothing and returns the same object.
        unsafe { msg_send![super(this), init] }
    }
}
