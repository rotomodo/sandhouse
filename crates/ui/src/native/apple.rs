//! "Continue with Apple" in the iOS and macOS apps: Apple's own sign-in
//! sheet (`ASAuthorizationController`, Face ID or Touch ID, no web page),
//! whose identity token and one-time code the app posts to
//! `/api/auth/apple/native` like any other sign-in form. The server side,
//! and why it wants each field, is `backend::auth::apple` and
//! `backend::routes::apple`.
//!
//! The sheet only appears for an app signed with the Sign in with Apple
//! entitlement and a provisioning profile that grants it; any other build
//! gets an error back at once, which shows as "didn't work". See
//! docs/guides/native-apps.md.

use std::cell::RefCell;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use dioxus::{core::Task, prelude::*};
use futures_channel::oneshot;
use models::auth::AuthError;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, ProtocolObject},
};
use objc2_authentication_services::{
    ASAuthorization, ASAuthorizationAppleIDCredential, ASAuthorizationAppleIDProvider, ASAuthorizationController,
    ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding, ASAuthorizationError,
    ASAuthorizationErrorDomain, ASAuthorizationRequest, ASAuthorizationScopeEmail, ASPresentationAnchor,
};
use objc2_foundation::{NSArray, NSData, NSError, NSObjectProtocol, NSString};
use sha2::{Digest, Sha256};

use super::{SessionEpoch, post_and_follow};
use crate::Route;

/// The sign-in page's Apple button: `start` shows Apple's sheet, and
/// `waiting` is true while it's up.
#[derive(Clone, Copy)]
pub struct AppleSignIn {
    pub waiting: Signal<bool>,
    task: Signal<Option<Task>>,
    epoch: Signal<u64>,
}

pub fn use_apple_sign_in() -> AppleSignIn {
    let epoch = use_context::<SessionEpoch>().0;
    AppleSignIn { waiting: use_signal(|| false), task: use_signal(|| None), epoch }
}

impl AppleSignIn {
    /// Does nothing while the sheet is already up.
    pub fn start(mut self) {
        if self.task.peek().is_some() {
            return;
        }
        self.waiting.set(true);
        let task = spawn(async move {
            // So a token can only be used for the sign-in that asked for it:
            // Apple signs its hash into the token, the server checks it.
            let nonce = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
            match sign_in(&nonce_hash(&nonce)).await {
                Ok(Credential { identity_token, authorization_code }) => {
                    let fields = vec![
                        ("identity_token".to_owned(), FormValue::Text(identity_token)),
                        ("authorization_code".to_owned(), FormValue::Text(authorization_code)),
                        ("nonce".to_owned(), FormValue::Text(nonce)),
                    ];
                    if let Err(err) = post_and_follow("/api/auth/apple/native", fields, self.epoch).await {
                        eprintln!("sandhouse: Sign in with Apple: {err:?}");
                        navigator().replace(Route::SignIn { error: AuthError::Apple.slug().to_owned() });
                    }
                }
                Err(Failure::Cancelled) => {}
                Err(Failure::Other(why)) => {
                    eprintln!("sandhouse: Sign in with Apple: {why}");
                    navigator().replace(Route::SignIn { error: AuthError::Apple.slug().to_owned() });
                }
            }
            self.waiting.set(false);
            self.task.set(None);
        });
        self.task.set(Some(task));
    }
}

/// What Apple's `nonce` field gets: the raw nonce's SHA-256, in hex, as
/// `backend::auth::apple_identity::nonce_hash` expects.
fn nonce_hash(raw: &str) -> String {
    Sha256::digest(raw.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the sheet hands back on success.
struct Credential {
    identity_token: String,
    authorization_code: String,
}

enum Failure {
    /// Closed the sheet: nothing to say.
    Cancelled,
    Other(String),
}

type Answer = Result<Credential, Failure>;

/// Shows Apple's sheet asking for the email, and waits for it to close.
async fn sign_in(nonce_hash: &str) -> Answer {
    // Dioxus runs the UI and its tasks on the main thread, as AppKit and
    // UIKit want.
    let mtm = MainThreadMarker::new().ok_or_else(|| Failure::Other("not on the main thread".to_owned()))?;
    let (sender, receiver) = oneshot::channel();
    let delegate = Delegate::new(mtm, sender);

    let controller = unsafe {
        let request = ASAuthorizationAppleIDProvider::new().createRequest();
        request.setRequestedScopes(Some(&NSArray::from_slice(&[ASAuthorizationScopeEmail])));
        request.setNonce(Some(&NSString::from_str(nonce_hash)));
        let request: Retained<ASAuthorizationRequest> = Retained::into_super(Retained::into_super(request));
        let controller = ASAuthorizationController::initWithAuthorizationRequests(
            ASAuthorizationController::alloc(),
            &NSArray::from_retained_slice(&[request]),
        );
        controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        controller.setPresentationContextProvider(Some(ProtocolObject::from_ref(&*delegate)));
        controller.performRequests();
        controller
    };

    // The controller only holds the delegate weakly, so both live here
    // until the answer comes.
    let answer = receiver.await.unwrap_or_else(|_| Err(Failure::Other("the sheet never answered".to_owned())));
    drop((controller, delegate));
    answer
}

pub struct Ivars {
    sender: RefCell<Option<oneshot::Sender<Answer>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Delegate
    // doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SandHouseAppleSignInDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl ASAuthorizationControllerDelegate for Delegate {
        #[unsafe(method(authorizationController:didCompleteWithAuthorization:))]
        fn did_complete(&self, _controller: &ASAuthorizationController, authorization: &ASAuthorization) {
            self.answer(credential(authorization));
        }

        #[unsafe(method(authorizationController:didCompleteWithError:))]
        fn did_fail(&self, _controller: &ASAuthorizationController, error: &NSError) {
            let cancelled =
                unsafe { &*error.domain() == ASAuthorizationErrorDomain } && error.code() == ASAuthorizationError::Canceled.0;
            self.answer(Err(if cancelled {
                Failure::Cancelled
            } else {
                Failure::Other(format!("{} ({})", error.localizedDescription(), error.code()))
            }));
        }
    }

    // The anchor method has to be in this block: objc2 checks at runtime
    // that each protocol's required methods are in its own impl.
    unsafe impl ASAuthorizationControllerPresentationContextProviding for Delegate {
        #[unsafe(method_id(presentationAnchorForAuthorizationController:))]
        fn anchor(&self, _controller: &ASAuthorizationController) -> Retained<ASPresentationAnchor> {
            window()
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, sender: oneshot::Sender<Answer>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { sender: RefCell::new(Some(sender)) });
        unsafe { msg_send![super(this), init] }
    }

    fn answer(&self, answer: Answer) {
        if let Some(sender) = self.ivars().sender.borrow_mut().take() {
            let _ = sender.send(answer);
        }
    }
}

/// The identity token and code out of a finished sign-in, both UTF-8.
fn credential(authorization: &ASAuthorization) -> Answer {
    let credential = unsafe { authorization.credential() };
    let any: &AnyObject = credential.as_ref();
    let apple = any
        .downcast_ref::<ASAuthorizationAppleIDCredential>()
        .ok_or_else(|| Failure::Other("not an Apple ID credential".to_owned()))?;
    let text = |data: Option<Retained<NSData>>, what: &str| {
        data.and_then(|data| String::from_utf8(data.to_vec()).ok())
            .ok_or_else(|| Failure::Other(format!("no {what} from Apple")))
    };
    Ok(Credential {
        identity_token: text(unsafe { apple.identityToken() }, "identity token")?,
        authorization_code: text(unsafe { apple.authorizationCode() }, "authorization code")?,
    })
}

/// The app's window (an `NSWindow` or `UIWindow`), for a sheet to show
/// over (also `web_auth`'s).
pub(super) fn window() -> Retained<NSObject> {
    let window = super::platform::window();
    #[cfg(target_os = "macos")]
    let raw = {
        use super::platform::tao::platform::macos::WindowExtMacOS;
        window.window.ns_window()
    };
    #[cfg(target_os = "ios")]
    let raw = {
        use super::platform::tao::platform::ios::WindowExtIOS;
        window.window.ui_window()
    };
    // SAFETY: tao hands out its live window, an NSObject subclass; retain
    // keeps it alive for as long as Apple holds on to it.
    unsafe { Retained::retain(raw.cast::<NSObject>()) }.expect("the app has a window")
}

#[cfg(test)]
mod tests {
    use super::nonce_hash;

    #[test]
    fn the_nonce_hash_is_sha256_in_hex() {
        // The same as the server's (backend::auth::apple_identity).
        assert_eq!(nonce_hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
