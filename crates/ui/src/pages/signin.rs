//! `/signin` and `/signup`: continue with Google (or Apple, in the iOS and
//! macOS apps), or sign in / sign up with an email and password. Two short
//! pages that link to each other, so each shows one choice: a button or the
//! form.
//!
//! Plain forms posting to `/api/auth/*`, like sign-out: they work before the
//! wasm loads, and the server's redirect (home, `/welcome` for a new
//! account, or back to the page with `?error=<slug>`) refreshes everything
//! that depends on who's signed in.

use dioxus::prelude::*;

use models::auth::{AuthError, EMAIL_MAX_CHARS, PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS};
use crate::{Route, components::{Brand, PostForm}};

#[component]
pub fn SignIn(error: String) -> Element {
    rsx! {
        document::Title { "Sign in · SandHouse" }
        AuthPage { title: "Sign in to SandHouse", error,
            PostForm { class: "form", action: "/api/auth/login",
                EmailField { id: "signin-email" }
                label { r#for: "signin-password", "Password" }
                input {
                    id: "signin-password",
                    r#type: "password",
                    name: "password",
                    autocomplete: "current-password",
                    maxlength: "{PASSWORD_MAX_CHARS}",
                    required: true,
                }
                Link { class: "auth-forgot", to: Route::ForgotPassword { sent: String::new() }, "Forgot password?" }
                button { class: "button button-primary auth-submit", r#type: "submit", "Sign in" }
            }
            p { class: "auth-switch",
                "New here? "
                Link { to: Route::SignUp { error: String::new() }, "Create an account" }
            }
        }
    }
}

#[component]
pub fn SignUp(error: String) -> Element {
    rsx! {
        document::Title { "Create an account · SandHouse" }
        AuthPage { title: "Create your SandHouse account", error,
            PostForm { class: "form", action: "/api/auth/register",
                EmailField { id: "signup-email" }
                label { r#for: "signup-password", "Password" }
                input {
                    id: "signup-password",
                    r#type: "password",
                    name: "password",
                    autocomplete: "new-password",
                    minlength: "{PASSWORD_MIN_CHARS}",
                    maxlength: "{PASSWORD_MAX_CHARS}",
                    "aria-describedby": "signup-password-hint",
                    required: true,
                }
                p { id: "signup-password-hint", class: "form-hint",
                    "At least {PASSWORD_MIN_CHARS} characters. A few random words work well."
                }
                button { class: "button button-primary auth-submit", r#type: "submit", "Create account" }
            }
            p { class: "auth-switch",
                "Already have an account? "
                Link { to: Route::sign_in(), "Sign in" }
            }
        }
    }
}

/// What both pages share: the brand, a heading, any error, Apple and Google,
/// an "or" before the page's own form (`children`), and the Terms line.
#[component]
fn AuthPage(title: &'static str, error: String, children: Element) -> Element {
    // Unknown slugs show nothing: the page never echoes the query string.
    let error = AuthError::from_slug(&error);

    rsx! {
        main { class: "auth",
            Brand {}
            h1 { class: "auth-title", "{title}" }
            if let Some(error) = error {
                p { class: "form-error", role: "alert", "{error.message()}" }
            }
            // Both sign up as well as in. Apple only in the iOS and macOS
            // apps: the App Store requires it there, and the website would
            // need Apple's web flow. Google not in the iOS app yet: it refuses
            // sign-in inside an app's web view, so it'll need the system's
            // sign-in sheet (docs/guides/native-apps.md).
            if cfg!(all(feature = "native", any(target_os = "macos", target_os = "ios"))) {
                AppleButton {}
            }
            if cfg!(any(not(feature = "native"), feature = "desktop", target_os = "ios")) {
                GoogleButton {}
            }
            if cfg!(any(not(feature = "native"), feature = "desktop", target_os = "ios")) {
                p { class: "auth-or", "or" }
            }
            {children}
            // On both pages: Google and Apple make an account from either,
            // and App Review (1.2) wants the Terms agreed to at sign-up.
            p { class: "auth-legal",
                "By continuing, you agree to the "
                Link { to: Route::Terms {}, "Terms of service" }
                " and "
                Link { to: Route::Privacy {}, "Privacy policy" }
                "."
            }
        }
    }
}

/// A plain link, not the router: the browser has to follow the redirects to
/// Google and back.
#[cfg(not(feature = "native"))]
#[component]
fn GoogleButton() -> Element {
    rsx! {
        a { class: "button button-ghost auth-google", href: "/api/auth/google/login", "Continue with Google" }
    }
}

/// The desktop apps: in the system's browser, which hands the app back a
/// code; the iOS app: in the system's sign-in sheet
/// (`native::browser_sign_in`).
#[cfg(any(feature = "desktop", target_os = "ios"))]
#[component]
fn GoogleButton() -> Element {
    let google = crate::native::browser_sign_in::use_browser_sign_in(crate::native::browser_sign_in::Provider::Google);
    // The desktop's opens a browser tab, which can get lost behind the app;
    // iOS's sheet covers the app until it's done.
    let waiting = move || (google.waiting)() && cfg!(feature = "desktop");
    rsx! {
        button {
            class: "button button-ghost auth-google",
            r#type: "button",
            onclick: move |_| google.start(),
            if waiting() { "Continue in your browser…" } else { "Continue with Google" }
        }
        if waiting() {
            p { class: "form-hint auth-google-hint", role: "status",
                "Finish signing in in the browser tab that opened. Didn't see one? Click again."
            }
        }
    }
}

#[cfg(all(feature = "native", not(any(feature = "desktop", target_os = "ios"))))]
#[component]
fn GoogleButton() -> Element {
    rsx! {}
}

/// Apple's sheet, in the iOS app (`native::apple`). Apple's style: its
/// logo and "Continue with Apple", black on light, white on dark, as big as
/// the other buttons.
#[cfg(all(feature = "native", target_os = "ios"))]
#[component]
fn AppleButton() -> Element {
    let apple = crate::native::apple::use_apple_sign_in();
    let waiting = apple.waiting;
    rsx! {
        button {
            class: "button auth-apple",
            r#type: "button",
            disabled: waiting(),
            onclick: move |_| apple.start(),
            AppleLogo {}
            "Continue with Apple"
        }
    }
}

/// The Mac app: Apple won't show its sheet to a Developer ID app, so it's
/// Apple's web page in the system's browser, as Google is
/// (`native::browser_sign_in`). Clicking again while waiting starts over.
#[cfg(all(feature = "desktop", target_os = "macos"))]
#[component]
fn AppleButton() -> Element {
    use crate::native::browser_sign_in::{Provider, use_browser_sign_in};
    let apple = use_browser_sign_in(Provider::Apple);
    let waiting = apple.waiting;
    rsx! {
        button {
            class: "button auth-apple",
            r#type: "button",
            onclick: move |_| apple.start(),
            AppleLogo {}
            if waiting() { "Continue in your browser…" } else { "Continue with Apple" }
        }
        if waiting() {
            p { class: "form-hint auth-google-hint", role: "status",
                "Finish signing in in the browser tab that opened. Didn't see one? Click again."
            }
        }
    }
}

#[cfg(any(all(feature = "native", target_os = "ios"), all(feature = "desktop", target_os = "macos")))]
#[component]
fn AppleLogo() -> Element {
    rsx! {
        svg { width: "17", height: "17", view_box: "0 0 24 24", "aria-hidden": "true",
            path { d: crate::components::icon::APPLE_LOGO }
        }
    }
}

#[cfg(not(any(all(feature = "native", target_os = "ios"), all(feature = "desktop", target_os = "macos"))))]
#[component]
fn AppleButton() -> Element {
    rsx! {}
}

#[component]
fn EmailField(id: &'static str) -> Element {
    rsx! {
        label { r#for: id, "Email" }
        input {
            id,
            r#type: "email",
            name: "email",
            autocomplete: "email",
            maxlength: "{EMAIL_MAX_CHARS}",
            required: true,
        }
    }
}
