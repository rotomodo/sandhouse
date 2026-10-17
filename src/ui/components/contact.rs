use dioxus::prelude::*;

use super::icon::{self, Icon};
use crate::{
    api,
    models::contact::{MESSAGE_MAX, SUPPORT_EMAIL, clean_email, clean_message},
    ui::{error_text, shell::use_my_boards},
};

/// Ties the link to its form; there's one footer per page.
const DIALOG: &str = "contact-form";

/// The footer's "Contact" link. Until the app has loaded it's a plain
/// `mailto:`; after, it opens a small form that emails support
/// (`api::contact`), with replies going to your account's email, or to one
/// you give when signed out.
///
/// The form is a `popover`, so it sits above the page, closes on Esc or a
/// click outside, and keeps what you typed when it does.
#[component]
pub fn ContactLink() -> Element {
    let signed_in = use_my_boards().boards.read().is_some();
    let mut email = use_signal(String::new);
    let mut message = use_signal(String::new);
    let mut website = use_signal(String::new);
    let mut sending = use_signal(|| false);
    let mut sent = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let open = move |evt: MouseEvent| {
        evt.prevent_default();
        // Writing again after the last one went: start fresh.
        if sent() {
            message.set(String::new());
            sent.set(false);
        }
        error.set(None);
        document::eval(&format!("document.getElementById({DIALOG:?})?.showPopover()"));
    };
    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let checked = clean_message(&message()).and_then(|_| if signed_in { Ok(()) } else { clean_email(&email()).map(drop) });
        if let Err(err) = checked {
            error.set(Some(sentence(&err)));
            return;
        }
        sending.set(true);
        error.set(None);
        spawn(async move {
            match api::contact::contact(message(), email(), website()).await {
                Ok(()) => sent.set(true),
                Err(err) => error.set(Some(sentence(&error_text(&err)))),
            }
            sending.set(false);
        });
    };

    rsx! {
        a { class: "footer-link", href: "mailto:{SUPPORT_EMAIL}", onclick: open, "Contact" }
        div {
            id: DIALOG,
            class: "contact",
            role: "dialog",
            "aria-labelledby": "contact-title",
            "popover": "auto",
            div { class: "contact-head",
                h2 { id: "contact-title", "Contact us" }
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
            if sent() {
                div { class: "contact-sent", role: "status",
                    p {
                        "Thanks, we've got it. "
                        if signed_in { "We'll reply to the email on your account." } else { "We'll reply to {email}." }
                    }
                    button {
                        class: "button button-primary button-small",
                        r#type: "button",
                        "popovertarget": DIALOG,
                        "popovertargetaction": "hide",
                        "Done"
                    }
                }
            } else {
                form { class: "form contact-form", onsubmit: submit, novalidate: true,
                    p { class: "contact-intro",
                        "A question, an idea, or something broken? Tell us here, or email "
                        a { href: "mailto:{SUPPORT_EMAIL}", "{SUPPORT_EMAIL}" }
                        "."
                    }
                    if !signed_in {
                        label { r#for: "contact-email", "Your email" }
                        input {
                            id: "contact-email",
                            r#type: "email",
                            autocomplete: "email",
                            required: true,
                            autofocus: true,
                            value: "{email}",
                            oninput: move |evt| email.set(evt.value()),
                        }
                    }
                    label { r#for: "contact-message", "Message" }
                    textarea {
                        id: "contact-message",
                        rows: "6",
                        maxlength: "{MESSAGE_MAX}",
                        required: true,
                        autofocus: signed_in,
                        value: "{message}",
                        oninput: move |evt| message.set(evt.value()),
                    }
                    if signed_in {
                        p { class: "form-hint contact-hint", "We'll reply to the email on your account." }
                    }
                    // For bots only: people never see it, so anything in it
                    // means the message is dropped.
                    div { class: "contact-website", "aria-hidden": "true",
                        label { r#for: "contact-website", "Website" }
                        input {
                            id: "contact-website",
                            tabindex: "-1",
                            autocomplete: "off",
                            value: "{website}",
                            oninput: move |evt| website.set(evt.value()),
                        }
                    }
                    if let Some(err) = error() {
                        p { class: "form-error", role: "alert", "{err}" }
                    }
                    div { class: "contact-actions",
                        button { class: "button button-primary button-small", r#type: "submit", disabled: sending(),
                            if sending() { "Sending…" } else { "Send" }
                        }
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            "popovertarget": DIALOG,
                            "popovertargetaction": "hide",
                            "Cancel"
                        }
                    }
                }
            }
        }
    }
}

/// Errors read as lowercase phrases ("write a message first"); in the form
/// they stand alone, so they start with a capital.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn errors_start_with_a_capital() {
        assert_eq!(sentence("write a message first"), "Write a message first");
        assert_eq!(sentence(""), "");
    }
}
