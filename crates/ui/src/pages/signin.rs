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

use crate::{
    Route,
    components::{Brand, PostForm},
    stored,
};
use models::auth::{AuthError, EMAIL_MAX_CHARS, PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS};

#[component]
pub fn SignIn(error: String) -> Element {
    rsx! {
        document::Title { "Sign in · SandHouse" }
        AuthPage { title: "Sign in to SandHouse", error: error.clone(),
            PostForm { class: "form", action: "/api/auth/login",
                EmailField { id: "signin-email", refill: AuthError::from_slug(&error).is_some() }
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
        AuthPage { title: "Create your SandHouse account", error: error.clone(),
            PostForm { class: "form", action: "/api/auth/register",
                EmailField { id: "signup-email", refill: AuthError::from_slug(&error).is_some() }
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
        AuthLayout {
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

/// The frame of the pages for getting in (signing in and up, a forgotten
/// password): the page's column, and on wide screens a panel of Dune's
/// brown beside it, only for looks (auth.css).
#[component]
pub(crate) fn AuthLayout(children: Element) -> Element {
    rsx! {
        div { class: "auth-split",
            main { class: "auth look-glass", {children} }
            div { class: "auth-art", "aria-hidden": "true" }
        }
    }
}

/// A plain link, not the router: the browser has to follow the redirects to
/// Google and back.
#[cfg(not(feature = "native"))]
#[component]
fn GoogleButton() -> Element {
    rsx! {
        a { class: "button button-ghost auth-google", href: "/api/auth/google/login",
            GoogleLogo {}
            "Continue with Google"
        }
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
            GoogleLogo {}
            if waiting() { "Continue in your browser…" } else { "Continue with Google" }
        }
        if waiting() {
            p { class: "form-hint auth-google-hint", role: "status",
                "Finish signing in in the browser tab that opened. Didn't see one? Click again."
            }
        }
    }
}

/// Google's "G", in its own four colours (its branding guidelines ask for
/// them on any background).
#[cfg(any(not(feature = "native"), feature = "desktop", target_os = "ios"))]
#[component]
fn GoogleLogo() -> Element {
    rsx! {
        svg { width: "18", height: "18", view_box: "0 0 48 48", "aria-hidden": "true",
            path {
                fill: "#EA4335",
                d: "M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z",
            }
            path {
                fill: "#4285F4",
                d: "M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z",
            }
            path {
                fill: "#FBBC05",
                d: "M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z",
            }
            path {
                fill: "#34A853",
                d: "M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z",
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

/// Where the email typed into either page waits out the trip to the server:
/// a failed try comes back to a fresh page (a page load, on the web), its
/// form empty.
const TYPED_EMAIL: &str = "sandhouse.auth-email";

/// The email field. With `refill` (the page is back with an error), the
/// email typed before goes back in; the password doesn't.
#[component]
fn EmailField(id: &'static str, refill: bool) -> Element {
    // `None` leaves the field as it is, so hydrating doesn't empty what was
    // typed before the wasm loaded.
    let mut email = use_signal(|| None::<String>);
    use_effect(use_reactive!(|refill| {
        if refill {
            spawn(async move {
                if let Some(typed) = stored::load(TYPED_EMAIL).await {
                    email.set(Some(typed));
                }
            });
        } else {
            stored::save(TYPED_EMAIL, None);
        }
    }));
    rsx! {
        label { r#for: id, "Email" }
        input {
            id,
            r#type: "email",
            name: "email",
            autocomplete: "email",
            maxlength: "{EMAIL_MAX_CHARS}",
            required: true,
            value: email(),
            oninput: move |evt| {
                let typed = evt.value();
                stored::save(TYPED_EMAIL, Some(&typed));
                email.set(Some(typed));
            },
        }
    }
}
