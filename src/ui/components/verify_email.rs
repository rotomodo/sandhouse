//! Confirming your email, before the things that wait on it (see
//! `CurrentUser::require_verified`). The top bar's banner says so on every
//! page; this is for the buttons that lead to one of those things, so they
//! say it straight away rather than after a form is filled in.
//!
//! - `NewBoardLink`: "Start a board", which for an unconfirmed account
//!   opens `VerifyEmailDialog` instead of going to `/boards/new`.
//! - `VerifyEmailDialog`: the popover it opens, one per page (the shell's).
//! - `VerifyEmailNote`: what both it and `/boards/new` itself say, with a
//!   button to send the link again.

use dioxus::prelude::*;

use super::icon::{self, Icon};
use crate::{
    api,
    models::user::User,
    ui::{Route, error_text},
};

/// Ties the buttons to the dialog.
const DIALOG: &str = "verify-email";

/// The signed-in user, if their email is still unconfirmed. Resolved during
/// server rendering, so the buttons arrive as what they'll be.
fn use_unconfirmed() -> Result<Option<User>, RenderError> {
    let user = use_server_future(api::current_user)?;
    let user = user.read();
    Ok(match &*user {
        Some(Ok(Some(user))) if !user.email_verified => Some(user.clone()),
        _ => None,
    })
}

/// A link to `/boards/new`, or for an unconfirmed account a button opening
/// `VerifyEmailDialog`. `title` doubles as its accessible name, for when
/// `children` is only an icon.
#[component]
pub fn NewBoardLink(class: String, title: Option<String>, children: Element) -> Element {
    if use_unconfirmed()?.is_some() {
        return rsx! {
            button {
                class: "{class}",
                r#type: "button",
                title: title.clone(),
                "aria-label": title,
                "popovertarget": DIALOG,
                {children}
            }
        };
    }
    rsx! {
        Link { class, to: Route::NewBoard {}, title: title.clone(), "aria-label": title, {children} }
    }
}

/// What the `NewBoardLink`s open. A `popover`, so it needs no wasm: the
/// browser opens it, and closes it on Esc or a click outside. Nothing for
/// confirmed accounts, whose links go straight through.
#[component]
pub fn VerifyEmailDialog() -> Element {
    let Some(user) = use_unconfirmed()? else {
        return rsx! {};
    };
    rsx! {
        div {
            id: DIALOG,
            class: "contact verify-dialog",
            role: "dialog",
            "aria-labelledby": "verify-email-title",
            "popover": "auto",
            div { class: "contact-head",
                h2 { id: "verify-email-title", "Confirm your email first" }
                button {
                    class: "contact-close",
                    r#type: "button",
                    title: "Close",
                    "aria-label": "Close",
                    "popovertarget": DIALOG,
                    "popovertargetaction": "hide",
                    Icon { paths: icon::CLOSE, size: 18 }
                }
            }
            VerifyEmailNote { email: user.email }
        }
    }
}

/// Why it's waiting, where the link went, and a way to get another.
#[component]
pub fn VerifyEmailNote(email: String) -> Element {
    // `None` until asked; then whether it went, or why not.
    let mut sent = use_signal(|| None::<Result<(), String>>);
    let mut sending = use_signal(|| false);

    let resend = move |_| {
        sending.set(true);
        spawn(async move {
            let result = api::account::resend_verification().await.map_err(|err| error_text(&err));
            sent.set(Some(result));
            sending.set(false);
        });
    };

    rsx! {
        div { class: "verify-note",
            p { class: "contact-intro",
                "Starting a board (and posting, messaging and joining boards) waits until you've confirmed your email. "
                "Open the link we sent to "
                strong { "{email}" }
                "."
            }
            div { class: "contact-actions",
                button {
                    class: "button button-primary button-small",
                    r#type: "button",
                    disabled: sending(),
                    onclick: resend,
                    if sending() { "Sending…" } else { "Send the link again" }
                }
                Link { class: "button button-ghost button-small", to: Route::AccountInfo { notice: String::new() }, "Change your email" }
            }
            match sent() {
                Some(Ok(())) => rsx! { p { class: "form-saved", role: "status", "Sent. Check your inbox (and spam folder)." } },
                Some(Err(err)) => rsx! { p { class: "form-error", role: "alert", "{err}" } },
                None => rsx! {},
            }
        }
    }
}
