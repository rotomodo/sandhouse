//! `/forgot` and `/reset`: getting back in after forgetting a password.
//! `/forgot` mails a link (see `backend::auth::reset`); the link opens
//! `/reset`, which sets a new one. Plain forms posting to `/api/auth/*`, like
//! sign-in, so they work before the wasm loads.

use dioxus::prelude::*;

use models::auth::{EMAIL_MAX_CHARS, PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS, ResetError};
use super::signin::AuthLayout;
use crate::{Route, components::{Brand, PostForm}};

#[component]
pub fn ForgotPassword(sent: String) -> Element {
    rsx! {
        document::Title { "Forgot password · SandHouse" }
        AuthLayout {
            Brand {}
            h1 { class: "auth-title", "Reset your password" }
            if sent.is_empty() {
                p { class: "auth-lead", "Enter your account's email and we'll send you a link to choose a new password." }
                PostForm { class: "form", action: "/api/auth/password/forgot",
                    label { r#for: "forgot-email", "Email" }
                    input {
                        id: "forgot-email",
                        r#type: "email",
                        name: "email",
                        autocomplete: "email",
                        maxlength: "{EMAIL_MAX_CHARS}",
                        required: true,
                    }
                    button { class: "button button-primary auth-submit", r#type: "submit", "Send reset link" }
                }
            } else {
                // The same whether or not there's an account: the page never
                // says who has one.
                p { class: "form-saved", role: "status",
                    "If there's an account with that email, a reset link is on its way. It works for an hour; check your spam folder too."
                }
            }
            BackToSignIn {}
        }
    }
}

#[component]
pub fn ResetPassword(token: String, error: String) -> Element {
    // Unknown slugs show nothing: the page never echoes the query string. No
    // token means a broken link.
    let error = ResetError::from_slug(&error).or(token.is_empty().then_some(ResetError::LinkDead));

    rsx! {
        document::Title { "Choose a new password · SandHouse" }
        AuthLayout {
            Brand {}
            h1 { class: "auth-title", "Choose a new password" }
            if let Some(error) = error {
                p { class: "form-error", role: "alert", "{error.message()}" }
            }
            if error == Some(ResetError::LinkDead) {
                Link { class: "button button-primary auth-submit", to: Route::ForgotPassword { sent: String::new() }, "Send a new link" }
            } else {
                PostForm { class: "form", action: "/api/auth/password/reset",
                    input { r#type: "hidden", name: "token", value: "{token}" }
                    label { r#for: "reset-password", "New password" }
                    input {
                        id: "reset-password",
                        r#type: "password",
                        name: "password",
                        autocomplete: "new-password",
                        minlength: "{PASSWORD_MIN_CHARS}",
                        maxlength: "{PASSWORD_MAX_CHARS}",
                        "aria-describedby": "reset-password-hint",
                        required: true,
                    }
                    p { id: "reset-password-hint", class: "form-hint",
                        "At least {PASSWORD_MIN_CHARS} characters. This signs you out everywhere else."
                    }
                    label { r#for: "reset-confirm", "Confirm new password" }
                    input {
                        id: "reset-confirm",
                        r#type: "password",
                        name: "confirm",
                        autocomplete: "new-password",
                        minlength: "{PASSWORD_MIN_CHARS}",
                        maxlength: "{PASSWORD_MAX_CHARS}",
                        required: true,
                    }
                    button { class: "button button-primary auth-submit", r#type: "submit", "Save and sign in" }
                }
            }
            BackToSignIn {}
        }
    }
}

#[component]
fn BackToSignIn() -> Element {
    rsx! {
        p { class: "auth-switch",
            "Remembered it? "
            Link { to: Route::sign_in(), "Sign in" }
        }
    }
}
