use dioxus::prelude::*;

use super::{ErrorLine, PopoverDialog, popover, use_mutation};
use models::contact::{MESSAGE_MAX, SUPPORT_EMAIL, clean_email, clean_message};
use crate::{error_text, shell::use_my_boards};

/// Ties the link to its form; there's one footer per page.
const DIALOG: &str = "contact-form";

/// The footer's "Contact" link. Until the app has loaded it's a plain
/// `mailto:`; after, it opens `ContactForm` in a small dialog.
///
/// The form is a `popover`, so it sits above the page, closes on Esc or a
/// click outside, and keeps what you typed when it does.
#[component]
pub fn ContactLink() -> Element {
    // Bumped on each opening, so writing again after the last one went
    // starts fresh.
    let mut opened = use_signal(|| 0u32);
    let open = move |evt: MouseEvent| {
        evt.prevent_default();
        opened += 1;
        popover::show(DIALOG);
    };

    rsx! {
        a { class: "footer-link", href: "mailto:{SUPPORT_EMAIL}", onclick: open, "Contact" }
        PopoverDialog { id: DIALOG, title: "Contact us",
            ContactForm { ids: "contact", dialog: Some(DIALOG), opened: opened() }
        }
    }
}

/// A form that emails support (`api::contact`), with replies going to your
/// account's email, or to one you give when signed out. In the footer's
/// dialog (`dialog`, its popover's id) or on a page of its own (`/support`).
/// `ids` prefixes its fields' ids, as both can be on one page. `opened`
/// counts the dialog's openings: a new one after a message went clears it
/// for the next.
#[component]
pub fn ContactForm(ids: &'static str, dialog: Option<&'static str>, #[props(default)] opened: u32) -> Element {
    let signed_in = use_my_boards().boards.read().is_some();
    let mut email = use_signal(String::new);
    let mut message = use_signal(String::new);
    let mut website = use_signal(String::new);
    let send = use_mutation();
    let mut sent = use_signal(|| false);

    let mut write_again = move || {
        message.set(String::new());
        sent.set(false);
        send.clear();
    };
    use_effect(use_reactive!(|opened| {
        let _ = opened;
        if *sent.peek() {
            write_again();
        } else {
            send.clear();
        }
    }));
    let submit = move |evt: FormEvent| {
        evt.prevent_default();
        let checked = clean_message(&message()).and_then(|_| if signed_in { Ok(()) } else { clean_email(&email()).map(drop) });
        if let Err(err) = checked {
            send.fail(sentence(&err));
            return;
        }
        send.clear();
        send.run_with(api::contact::contact(message(), email(), website()), move |()| sent.set(true), |err| {
            Some(sentence(&error_text(&err)))
        });
    };
    let (email_id, message_id, website_id) = (format!("{ids}-email"), format!("{ids}-message"), format!("{ids}-website"));

    if sent() {
        return rsx! {
            div { class: "contact-sent", role: "status",
                p {
                    "Thanks, we've got it. "
                    if signed_in { "We'll reply to the email on your account." } else { "We'll reply to {email}." }
                }
                match dialog {
                    Some(dialog) => rsx! {
                        button {
                            class: "button button-primary button-small",
                            r#type: "button",
                            "popovertarget": dialog,
                            "popovertargetaction": "hide",
                            "Done"
                        }
                    },
                    None => rsx! {
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: move |_| write_again(),
                            "Send another"
                        }
                    },
                }
            }
        };
    }
    rsx! {
        form { class: "form contact-form", onsubmit: submit, novalidate: true,
            if dialog.is_some() {
                p { class: "contact-intro",
                    "A question, an idea, or something broken? Tell us here, or email "
                    a { href: "mailto:{SUPPORT_EMAIL}", "{SUPPORT_EMAIL}" }
                    "."
                }
            }
            if !signed_in {
                label { r#for: "{email_id}", "Your email" }
                input {
                    id: "{email_id}",
                    r#type: "email",
                    autocomplete: "email",
                    required: true,
                    autofocus: dialog.is_some(),
                    value: "{email}",
                    oninput: move |evt| email.set(evt.value()),
                }
            }
            label { r#for: "{message_id}", "Message" }
            textarea {
                id: "{message_id}",
                rows: "6",
                maxlength: "{MESSAGE_MAX}",
                required: true,
                autofocus: signed_in && dialog.is_some(),
                value: "{message}",
                oninput: move |evt| message.set(evt.value()),
            }
            if signed_in {
                p { class: "form-hint contact-hint", "We'll reply to the email on your account." }
            }
            // For bots only: people never see it, so anything in it means
            // the message is dropped.
            div { class: "contact-website", "aria-hidden": "true",
                label { r#for: "{website_id}", "Website" }
                input {
                    id: "{website_id}",
                    tabindex: "-1",
                    autocomplete: "off",
                    value: "{website}",
                    oninput: move |evt| website.set(evt.value()),
                }
            }
            ErrorLine { error: send.error() }
            div { class: "contact-actions",
                button { class: "button button-primary button-small", r#type: "submit", disabled: send.busy(),
                    if send.busy() { "Sending…" } else { "Send" }
                }
                if let Some(dialog) = dialog {
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        "popovertarget": dialog,
                        "popovertargetaction": "hide",
                        "Cancel"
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
