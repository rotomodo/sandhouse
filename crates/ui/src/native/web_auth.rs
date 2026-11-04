//! The iOS app's sign-in sheet for Google (`browser_sign_in`):
//! `ASWebAuthenticationSession`, the system's own sheet over the app. It
//! shares Safari's cookies (someone signed in to Google there needn't
//! again), which is why Google allows it where it refuses web views, and it
//! closes itself on the redirect to the app's scheme
//! (`backend::auth::app_sign_in::APP_CALLBACK`), handing over the address.
//! Only the session the app started gets that redirect, so no other app
//! can catch it.

#![allow(deprecated)] // initWithURL:callbackURLScheme: is iOS 12's; its successor needs iOS 17.4.

use std::io;

use block2::RcBlock;
use futures_channel::oneshot;
use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send,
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
    let sender = std::cell::RefCell::new(Some(sender));
    let done = RcBlock::new(move |back: *mut NSURL, error: *mut NSError| {
        let answer = match (unsafe { back.as_ref() }, unsafe { error.as_ref() }) {
            (Some(back), _) => Ok(back.absoluteString().map(|text| text.to_string())),
            (None, Some(error))
                if unsafe { &*error.domain() == ASWebAuthenticationSessionErrorDomain }
                    && error.code() == ASWebAuthenticationSessionErrorCode::CanceledLogin.0 =>
            {
                Ok(None)
            }
            (None, Some(error)) => Err(io::Error::other(error.localizedDescription().to_string())),
            (None, None) => Ok(None),
        };
        if let Some(sender) = sender.borrow_mut().take() {
            let _ = sender.send(answer);
        }
    });

    let anchor = Anchor::new(mtm);
    let session = unsafe {
        ASWebAuthenticationSession::initWithURL_callbackURLScheme_completionHandler(
            ASWebAuthenticationSession::alloc(),
            &start,
            Some(&NSString::from_str(SCHEME)),
            RcBlock::as_ptr(&done),
        )
    };
    unsafe {
        session.setPresentationContextProvider(Some(ProtocolObject::from_ref(&*anchor)));
        // Safari's cookies: signed in to Google there, signed in here.
        session.setPrefersEphemeralWebBrowserSession(false);
        if !session.start() {
            return Err(io::Error::other("the sign-in sheet didn't open"));
        }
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
    struct Anchor;

    unsafe impl NSObjectProtocol for Anchor {}

    unsafe impl ASWebAuthenticationPresentationContextProviding for Anchor {
        /// The app's window, for the sheet to show over.
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, _session: &ASWebAuthenticationSession) -> Retained<ASPresentationAnchor> {
            window()
        }
    }
);

impl Anchor {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}
