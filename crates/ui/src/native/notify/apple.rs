//! Notifications on Apple platforms, through UserNotifications: asking
//! permission, the icon's badge, a delegate that says what to show while
//! the app's in front and where a tap goes, and on the Mac, showing them.
//! On iOS, also registering for pushes: tao owns the app delegate, which is
//! where UIKit hands over the device token, so the two methods for it are
//! added to tao's delegate class at launch (`register_for_pushes`).

use std::sync::Mutex;

use block2::RcBlock;
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
    AnyThread,
};
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNNotification, UNNotificationPresentationOptions, UNNotificationResponse,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use tokio::sync::Notify;

/// The answer to asking permission: `None` until it comes.
static ALLOWED: Mutex<Option<bool>> = Mutex::new(None);
static ALLOWED_WAKE: Notify = Notify::const_new();

/// UserNotifications only works in an app bundle (not a bare `cargo run`
/// binary), and crashes the process outside one.
fn bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// The center, with our delegate on it (set once, before anything's shown,
/// so a tap that launched the app still finds it).
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    if !bundled() {
        return None;
    }
    static SET: std::sync::Once = std::sync::Once::new();
    let center = UNUserNotificationCenter::currentNotificationCenter();
    SET.call_once(|| {
        let delegate = Delegate::new();
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center only holds it weakly; it's needed for good.
        std::mem::forget(delegate);
    });
    Some(center)
}

/// Asks to show alerts, badges and sounds (the system asks once; after
/// that it answers at once), and waits for the answer.
pub async fn ask() -> bool {
    let Some(center) = center() else { return false };
    let answer = RcBlock::new(|granted: Bool, error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
            eprintln!("sandhouse: asking to notify: {}", error.localizedDescription());
        }
        *ALLOWED.lock().unwrap() = Some(granted.as_bool());
        ALLOWED_WAKE.notify_one();
    });
    let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge | UNAuthorizationOptions::Sound;
    center.requestAuthorizationWithOptions_completionHandler(options, &answer);
    loop {
        if let Some(allowed) = *ALLOWED.lock().unwrap() {
            return allowed;
        }
        ALLOWED_WAKE.notified().await;
    }
}

/// The icon's number; 0 takes it away.
pub fn set_badge(count: i64) {
    let Some(center) = center() else { return };
    center.setBadgeCount_withCompletionHandler(count.max(0) as isize, None);
}

/// Shows `notice` now, with its path for a click to go to.
#[cfg(target_os = "macos")]
pub fn show(notice: &models::push::PushNotice) {
    use objc2_foundation::NSDictionary;
    use objc2_user_notifications::{UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound};

    let Some(center) = center() else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notice.title));
    content.setBody(&NSString::from_str(&notice.body));
    content.setThreadIdentifier(&NSString::from_str(&notice.thread));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let key = NSString::from_str("path");
    let path = NSString::from_str(&notice.path);
    let info = NSDictionary::<NSString, AnyObject>::from_slices(&[&*key], &[&**path]);
    // SAFETY: a dictionary of strings is a valid userInfo.
    unsafe { content.setUserInfo(&Retained::cast_unchecked(info)) };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&notice.id.to_string()),
        &content,
        None,
    );
    let done = RcBlock::new(|error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
            eprintln!("sandhouse: showing a notification: {}", error.localizedDescription());
        }
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
}

/// The path a notification carries (`backend::push::payload`, or `show`).
fn path_of(notification: &UNNotification) -> Option<String> {
    let info = notification.request().content().userInfo();
    let value = info.objectForKey(&NSString::from_str("path"))?;
    value.downcast_ref::<NSString>().map(|path| path.to_string())
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Delegate
    // doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "SandHouseNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// One arriving while the app's in front: shown unless it's about
        /// the page on screen.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            notification: &UNNotification,
            completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            let here = path_of(notification).is_some_and(|path| super::showing(&path));
            let options = if here {
                UNNotificationPresentationOptions::empty()
            } else {
                UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound
            };
            completion.call((options,));
        }

        /// Tapped, or clicked: off to its page.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &block2::DynBlock<dyn Fn()>,
        ) {
            if let Some(path) = path_of(&response.notification()) {
                super::clicked(path);
            }
            completion.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// The device token UIKit handed over, in hex, once it has.
#[cfg(target_os = "ios")]
static TOKEN: Mutex<Option<String>> = Mutex::new(None);
#[cfg(target_os = "ios")]
static TOKEN_WAKE: Notify = Notify::const_new();

/// The iOS app's part: asks permission, registers for pushes, and gives the
/// server the device token, or takes it back if notifications are off.
#[cfg(target_os = "ios")]
pub async fn push_device() {
    if !register_for_pushes() {
        return;
    }
    let allowed = ask().await;
    let token = loop {
        if let Some(token) = TOKEN.lock().unwrap().clone() {
            break token;
        }
        TOKEN_WAKE.notified().await;
    };
    // A development build's token is for APNs' sandbox.
    let sandbox = cfg!(debug_assertions);
    let sent = if allowed {
        api::push::register_device(token, sandbox).await
    } else {
        api::push::forget_device(token).await
    };
    if let Err(err) = sent {
        eprintln!("sandhouse: telling the server about this device: {err}");
    }
}

/// Adds the token callbacks to tao's app delegate and asks UIKit for a
/// token. False if it can't (no delegate, not bundled).
#[cfg(target_os = "ios")]
fn register_for_pushes() -> bool {
    use objc2::{MainThreadMarker, runtime::{AnyClass, Imp, Sel}, sel};
    use objc2_foundation::NSData;
    use objc2_ui_kit::UIApplication;

    unsafe extern "C-unwind" fn did_register(_this: &AnyObject, _cmd: Sel, _app: &AnyObject, token: &NSData) {
        let hex: String = token.to_vec().iter().map(|byte| format!("{byte:02x}")).collect();
        *TOKEN.lock().unwrap() = Some(hex);
        TOKEN_WAKE.notify_one();
    }
    unsafe extern "C-unwind" fn did_fail(_this: &AnyObject, _cmd: Sel, _app: &AnyObject, error: &NSError) {
        // The simulator, or a build without the push entitlement.
        eprintln!("sandhouse: no push token: {}", error.localizedDescription());
    }

    let (Some(mtm), true) = (MainThreadMarker::new(), bundled()) else { return false };
    // tao's (platform_impl/ios/view.rs), registered before the app started.
    let Some(class) = AnyClass::get(c"AppDelegate") else {
        eprintln!("sandhouse: no AppDelegate class to take push tokens");
        return false;
    };
    // SAFETY: the functions match the selectors' types ("v@:@@": no
    // return, self, _cmd, and two objects), and adding methods to a
    // registered class is allowed.
    unsafe {
        let class = class as *const AnyClass as *mut AnyClass;
        let register: Imp = std::mem::transmute(
            did_register as unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSData),
        );
        let fail: Imp =
            std::mem::transmute(did_fail as unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSError));
        let types = c"v@:@@".as_ptr();
        objc2::ffi::class_addMethod(class, sel!(application:didRegisterForRemoteNotificationsWithDeviceToken:), register, types);
        objc2::ffi::class_addMethod(class, sel!(application:didFailToRegisterForRemoteNotificationsWithError:), fail, types);
    }

    let app = UIApplication::sharedApplication(mtm);
    // UIKit notes what its delegate can do when it's set, so setting it
    // again makes it see the methods just added (as Firebase does).
    unsafe {
        let delegate: Option<Retained<AnyObject>> = msg_send![&app, delegate];
        let Some(delegate) = delegate else { return false };
        let _: () = msg_send![&app, setDelegate: std::ptr::null::<AnyObject>()];
        let _: () = msg_send![&app, setDelegate: &*delegate];
        // UIKit owned the delegate UIApplicationMain made, and let it go
        // when it was cleared; the property doesn't retain. So this
        // reference keeps it alive for the app's life: dropped, the
        // delegate was freed, and UIKit crashed on its next call (a push
        // token invalidated).
        std::mem::forget(delegate);
    }
    app.registerForRemoteNotifications();
    true
}
