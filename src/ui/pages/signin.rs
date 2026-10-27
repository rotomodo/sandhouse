//! `/signin` and `/signup`: continue with Google, or sign in / sign up with
//! an email and password. Two short pages that link to each other, so each
//! shows one choice: Google or the form.
//!
//! Plain forms posting to `/api/auth/*`, like sign-out: they work before the
//! wasm loads, and the server's redirect (home, `/welcome` for a new
//! account, or back to the page with `?error=<slug>`) refreshes everything
//! that depends on who's signed in.

use dioxus::prelude::*;

use crate::{
    models::auth::{AuthError, EMAIL_MAX_CHARS, PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS},
    ui::{Route, components::{Brand, PostForm}},
};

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
                Link { to: Route::SignIn { error: String::new() }, "Sign in" }
            }
            // Covers Google as well as the form: both make an account here.
            p { class: "auth-legal",
                "By creating an account, you agree to the "
                Link { to: Route::Terms {}, "Terms of service" }
                " and "
                Link { to: Route::Privacy {}, "Privacy policy" }
                "."
            }
        }
    }
}

/// What both pages share: the brand, a heading, any error, Google, and an
/// "or" before the page's own form (`children`).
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
            // A plain link, not the router: the browser has to follow the
            // redirects to Google and back. Signs up as well as in. Not in
            // the native apps yet: Google refuses sign-in inside an app's
            // web view, so they'll need the system's sign-in sheet.
            if cfg!(not(feature = "native")) {
                a { class: "button button-ghost auth-google", href: "/api/auth/google/login", "Continue with Google" }
                p { class: "auth-or", "or" }
            }
            {children}
        }
    }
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
