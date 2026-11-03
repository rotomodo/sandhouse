//! The Account section: how you sign in (email, password), signing out
//! (here or everywhere else), and deleting the account.

use dioxus::prelude::*;

use super::{AccountContext, blocked::BlockedSection, use_account};
use models::{
    account::EmailNotice,
    auth::{EMAIL_MAX_CHARS, PASSWORD_MAX_CHARS, PASSWORD_MIN_CHARS},
    user::User,
};
use crate::{
    components::{FormStatus, PostForm, StatusLine, SubmitButton},
    error_text,
};

#[component]
pub fn AccountInfo(notice: String) -> Element {
    let AccountContext { user, has_password, google_linked, apple_linked } = use_account();
    // Unknown slugs show nothing: the page never echoes the query string.
    let notice = EmailNotice::from_slug(&notice);

    rsx! {
        header { class: "account-section-head",
            h1 { "Account" }
            p { "Manage authentication, blocked users, and account deletion." }
        }
        if let Some(notice) = notice {
            p {
                class: if notice.is_error() { "form-error" } else { "form-saved" },
                role: if notice.is_error() { "alert" } else { "status" },
                "{notice.message()}"
            }
        }
        SignInSection { user, has_password, google_linked, apple_linked }
        SignOutSection {}
        BlockedSection {}
        DeleteSection { user, has_password }
    }
}

// ---------------------------------------------------------------------------
// Signing in: email and password
// ---------------------------------------------------------------------------

#[component]
fn SignInSection(user: Signal<User>, has_password: Signal<bool>, google_linked: bool, apple_linked: bool) -> Element {
    let email_note = match (user.read().email_verified, google_linked) {
        (true, _) => "Confirmed.",
        (false, true) => "Not confirmed yet. Open the link we emailed you, or sign in with Google under this address.",
        (false, false) => "Not confirmed yet. Open the link we emailed you.",
    };

    rsx! {
        section { class: "card", "aria-labelledby": "signin-heading",
            h2 { id: "signin-heading", "Signing in" }
            p { class: "form-hint account-methods",
                {sign_in_methods(google_linked, apple_linked, has_password())}
            }
            EmailForm { user, has_password, note: email_note }
            hr { class: "account-divider" }
            PasswordForm { has_password }
        }
    }
}

/// How this account signs in, in words.
fn sign_in_methods(google: bool, apple: bool, password: bool) -> &'static str {
    match (google, apple, password) {
        (true, true, true) => "You can sign in with Google, with Apple, or with your email and password.",
        (true, true, false) => "You sign in with Google or Apple. Set a password below to also sign in with your email.",
        (true, false, true) => "You can sign in with Google or with your email and password.",
        (true, false, false) => "You sign in with Google. Set a password below to also sign in with your email.",
        (false, true, true) => "You can sign in with Apple or with your email and password.",
        (false, true, false) => "You sign in with Apple. Set a password below to also sign in with your email.",
        (false, false, _) => "You sign in with your email and password.",
    }
}

#[component]
fn EmailForm(user: Signal<User>, has_password: Signal<bool>, note: &'static str) -> Element {
    let mut email = use_signal(|| user.read().email.clone());
    let mut current_password = use_signal(String::new);
    let mut status = use_signal(|| FormStatus::Idle);

    let unchanged = email.read().trim() == user.read().email;

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let new_email = email.read().trim().to_owned();
        let password = has_password().then(|| current_password.read().clone());
        status.set(FormStatus::Saving);
        spawn(async move {
            match api::account::change_email(new_email, password).await {
                Ok(updated) => {
                    email.set(updated.email.clone());
                    user.set(updated);
                    current_password.set(String::new());
                    status.set(FormStatus::Saved("Email changed."));
                }
                Err(err) => status.set(FormStatus::Failed(error_text(&err))),
            }
        });
    };

    rsx! {
        form { class: "form", onsubmit: submit,
            label { r#for: "email", "Email" }
            input {
                id: "email",
                r#type: "email",
                name: "email",
                autocomplete: "email",
                maxlength: "{EMAIL_MAX_CHARS}",
                "aria-describedby": "email-hint",
                required: true,
                value: "{email}",
                oninput: move |evt| {
                    email.set(evt.value());
                    status.set(FormStatus::Idle);
                },
            }
            p { id: "email-hint", class: "form-hint", "{note}" }
            if !user.read().email_verified && unchanged {
                ResendLink {}
            }
            // Only when it's about to change, to keep the form short.
            if has_password() && !unchanged {
                label { r#for: "email-password", "Current password" }
                input {
                    id: "email-password",
                    r#type: "password",
                    autocomplete: "current-password",
                    maxlength: "{PASSWORD_MAX_CHARS}",
                    required: true,
                    value: "{current_password}",
                    oninput: move |evt| current_password.set(evt.value()),
                }
            }
            StatusLine { status }
            SubmitButton { status, disabled: unchanged, label: "Change email" }
        }
    }
}

/// "Send the link again", for an unconfirmed email. A plain button rather
/// than a form: it sits inside the email form.
#[component]
fn ResendLink() -> Element {
    let mut status = use_signal(|| FormStatus::Idle);

    let resend = move |_| {
        status.set(FormStatus::Saving);
        spawn(async move {
            match api::account::resend_verification().await {
                Ok(()) => status.set(FormStatus::Saved("Sent. Check your inbox (and spam folder).")),
                Err(err) => status.set(FormStatus::Failed(error_text(&err))),
            }
        });
    };

    rsx! {
        button {
            class: "button button-ghost",
            r#type: "button",
            disabled: status() == FormStatus::Saving,
            onclick: resend,
            if status() == FormStatus::Saving { "Sending…" } else { "Send the link again" }
        }
        StatusLine { status }
    }
}

#[component]
fn PasswordForm(has_password: Signal<bool>) -> Element {
    let mut current_password = use_signal(String::new);
    let mut new_password = use_signal(String::new);
    let mut status = use_signal(|| FormStatus::Idle);

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let current = has_password().then(|| current_password.read().clone());
        let new = new_password();
        status.set(FormStatus::Saving);
        spawn(async move {
            match api::account::change_password(current, new).await {
                Ok(()) => {
                    current_password.set(String::new());
                    new_password.set(String::new());
                    status.set(FormStatus::Saved(if has_password() {
                        "Password changed. Your other devices were signed out."
                    } else {
                        "Password set. Your other devices were signed out."
                    }));
                    has_password.set(true);
                }
                Err(err) => status.set(FormStatus::Failed(error_text(&err))),
            }
        });
    };

    let submit_label = if has_password() { "Change password" } else { "Set password" };

    rsx! {
        form { class: "form", onsubmit: submit,
            if has_password() {
                label { r#for: "current-password", "Current password" }
                input {
                    id: "current-password",
                    r#type: "password",
                    autocomplete: "current-password",
                    maxlength: "{PASSWORD_MAX_CHARS}",
                    required: true,
                    value: "{current_password}",
                    oninput: move |evt| current_password.set(evt.value()),
                }
            }
            label { r#for: "new-password",
                if has_password() { "New password" } else { "Password" }
            }
            input {
                id: "new-password",
                r#type: "password",
                autocomplete: "new-password",
                minlength: "{PASSWORD_MIN_CHARS}",
                maxlength: "{PASSWORD_MAX_CHARS}",
                "aria-describedby": "new-password-hint",
                required: true,
                value: "{new_password}",
                oninput: move |evt| {
                    new_password.set(evt.value());
                    status.set(FormStatus::Idle);
                },
            }
            p { id: "new-password-hint", class: "form-hint",
                "At least {PASSWORD_MIN_CHARS} characters. A few random words work well."
            }
            StatusLine { status }
            SubmitButton { status, disabled: false, label: submit_label }
        }
    }
}

// ---------------------------------------------------------------------------
// Signing out
// ---------------------------------------------------------------------------

#[component]
fn SignOutSection() -> Element {
    let mut status = use_signal(|| FormStatus::Idle);

    let sign_out_others = move |_| {
        status.set(FormStatus::Saving);
        spawn(async move {
            match api::account::sign_out_other_devices().await {
                Ok(0) => status.set(FormStatus::Saved("You weren't signed in anywhere else.")),
                Ok(_) => status.set(FormStatus::Saved("Signed out everywhere else.")),
                Err(err) => status.set(FormStatus::Failed(error_text(&err))),
            }
        });
    };

    rsx! {
        section { class: "card", "aria-labelledby": "signout-heading",
            h2 { id: "signout-heading", "Sign out" }
            // A form, not a fetch: works before the wasm loads, and the
            // server's redirect home refreshes everything that depends on it.
            PostForm { class: "account-actions", action: "/api/auth/logout",
                button { class: "button button-primary", r#type: "submit", "Sign out" }
            }
            hr { class: "account-divider" }
            p { class: "form-hint account-methods",
                "Signed in on a computer you don't use anymore? Sign out everywhere but here."
            }
            StatusLine { status }
            div { class: "account-actions",
                button {
                    class: "button button-ghost",
                    r#type: "button",
                    disabled: status() == FormStatus::Saving,
                    onclick: sign_out_others,
                    "Sign out other devices"
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Deleting the account
// ---------------------------------------------------------------------------

#[component]
fn DeleteSection(user: Signal<User>, has_password: Signal<bool>) -> Element {
    // Folded away until asked for, so it's never filled in by accident.
    let mut open = use_signal(|| false);
    let mut confirm_email = use_signal(String::new);
    let mut current_password = use_signal(String::new);
    let mut status = use_signal(|| FormStatus::Idle);

    let email = user.read().email.clone();
    let matches = confirm_email.read().trim().eq_ignore_ascii_case(&email);
    let deleting = status() == FormStatus::Saving;

    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let confirm = confirm_email.read().trim().to_owned();
        let password = has_password().then(|| current_password.read().clone());
        status.set(FormStatus::Saving);
        spawn(async move {
            match api::account::delete_account(confirm, password).await {
                // A full load rather than a route change, so nothing on the
                // page still thinks someone's signed in.
                Ok(()) => {
                    document::eval("window.location.replace('/')");
                }
                Err(err) => {
                    current_password.set(String::new());
                    status.set(FormStatus::Failed(error_text(&err)));
                }
            }
        });
    };

    rsx! {
        section { class: "card account-danger", "aria-labelledby": "delete-heading",
            h2 { id: "delete-heading", "Delete account" }
            p { class: "form-hint account-methods",
                "Deletes your profile, posts, comments, responses, messages and photos for good. This can't be undone."
            }
            if !open() {
                div { class: "account-actions",
                    button {
                        class: "button button-danger",
                        r#type: "button",
                        onclick: move |_| open.set(true),
                        "Delete my account…"
                    }
                }
            } else {
                form { class: "form", onsubmit: submit,
                    label { r#for: "delete-email", "Type your email, {email}, to confirm" }
                    input {
                        id: "delete-email",
                        r#type: "email",
                        autocomplete: "off",
                        maxlength: "{EMAIL_MAX_CHARS}",
                        required: true,
                        value: "{confirm_email}",
                        oninput: move |evt| {
                            confirm_email.set(evt.value());
                            status.set(FormStatus::Idle);
                        },
                    }
                    if has_password() {
                        label { r#for: "delete-password", "Current password" }
                        input {
                            id: "delete-password",
                            r#type: "password",
                            autocomplete: "current-password",
                            maxlength: "{PASSWORD_MAX_CHARS}",
                            required: true,
                            value: "{current_password}",
                            oninput: move |evt| current_password.set(evt.value()),
                        }
                    } else {
                        // Not a Google link: Apple-only accounts land here too,
                        // and the iOS app has no Google sign-in.
                        p { class: "form-hint",
                            "You'll need to have signed in within the last {api::account::DELETE_SIGN_IN_MINUTES} minutes. "
                            "If it's been longer, sign out, sign in again, then come back here."
                        }
                    }
                    StatusLine { status }
                    div { class: "account-actions",
                        button {
                            class: "button button-danger",
                            r#type: "submit",
                            disabled: deleting || !matches,
                            if deleting { "Deleting…" } else { "Delete my account forever" }
                        }
                        button {
                            class: "button button-ghost",
                            r#type: "button",
                            disabled: deleting,
                            onclick: move |_| {
                                open.set(false);
                                confirm_email.set(String::new());
                                current_password.set(String::new());
                                status.set(FormStatus::Idle);
                            },
                            "Cancel"
                        }
                    }
                }
            }
        }
    }
}
