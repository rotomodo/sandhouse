//! A dialog drawn above the page as a `popover`: the browser opens and
//! closes it (Esc, a click outside, a `popovertarget` button), so it needs
//! no wasm to work. The `contact` classes are styled in `footer.css`, the
//! contact form being the first of them.

use dioxus::prelude::*;

use super::icon::{self, Icon};

/// `id`'s popover dialog: `title` (as `{id}-title`) and a close button,
/// then the children. `class` goes after `contact`.
#[component]
pub fn PopoverDialog(
    id: &'static str,
    #[props(default)] class: &'static str,
    #[props(into)] title: String,
    children: Element,
) -> Element {
    let class = if class.is_empty() { "contact".to_owned() } else { format!("contact {class}") };
    rsx! {
        div { id, class, role: "dialog", "aria-labelledby": "{id}-title", "popover": "auto",
            div { class: "contact-head",
                h2 { id: "{id}-title", "{title}" }
                button {
                    class: "contact-close",
                    r#type: "button",
                    title: "Close",
                    "aria-label": "Close",
                    "popovertarget": id,
                    "popovertargetaction": "hide",
                    Icon { paths: icon::CLOSE, size: 18 }
                }
            }
            {children}
        }
    }
}

/// A dialog form's footer: its button (`label`, `busy_label` while `busy`)
/// and Cancel, which closes `dialog`. The button submits the form, or,
/// given `onclick`, is a plain button doing that (`danger` for a red one,
/// a Delete).
#[component]
pub fn DialogActions(
    dialog: &'static str,
    #[props(into)] label: String,
    #[props(default)] busy: bool,
    /// What the button says while `busy` ("Deleting…"); `label` if empty.
    #[props(default)]
    busy_label: &'static str,
    /// Off for another reason too (nothing changed yet).
    #[props(default)]
    disabled: bool,
    #[props(default)] danger: bool,
    onclick: Option<EventHandler<MouseEvent>>,
) -> Element {
    let class = if danger { "button button-danger button-small" } else { "button button-primary button-small" };
    let kind = if onclick.is_some() { "button" } else { "submit" };
    rsx! {
        div { class: "contact-actions space-actions",
            button {
                class,
                r#type: kind,
                disabled: busy || disabled,
                onclick: move |event| {
                    if let Some(onclick) = onclick {
                        onclick.call(event);
                    }
                },
                if busy && !busy_label.is_empty() { "{busy_label}" } else { "{label}" }
            }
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

/// Opens popover `id` from code (a button can use `popovertarget`).
pub fn show(id: &str) {
    let _ = document::eval("document.getElementById(await dioxus.recv())?.showPopover()").send(id);
}

/// Closes popover `id`.
pub fn hide(id: &str) {
    let _ = document::eval("document.getElementById(await dioxus.recv())?.hidePopover()").send(id);
}
