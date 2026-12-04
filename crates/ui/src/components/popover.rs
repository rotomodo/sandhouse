//! A dialog drawn above the page as a `popover`: the browser opens and
//! closes it (Esc, a click outside, a `popovertarget` button), so it needs
//! no wasm to work. The `contact` classes are styled in `footer.css`, the
//! contact form being the first of them.

use dioxus::prelude::*;

use super::{IconButton, SaveButton, icon};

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
                IconButton {
                    class: "contact-close",
                    label: "Close",
                    icon: icon::CLOSE,
                    size: 18,
                    "popovertarget": id,
                    "popovertargetaction": "hide",
                }
            }
            {children}
        }
    }
}

/// A dialog form's footer: its button (`label`, `busy_label` while `busy`)
/// and Cancel, which closes `dialog`. The button submits the form, or,
/// given `onclick`, is a plain button doing that (`danger` for a red one,
/// a Delete). Otherwise it's a `SaveButton`: `saved` while nothing's
/// changed.
#[component]
pub fn DialogActions(
    dialog: &'static str,
    #[props(into)] label: String,
    #[props(default)] busy: bool,
    /// What the button says while `busy` ("Deleting…"); `label` if empty.
    #[props(default)]
    busy_label: &'static str,
    /// Nothing's changed since it was saved: the button says "Saved".
    #[props(default)]
    saved: bool,
    #[props(default)] danger: bool,
    onclick: Option<EventHandler<MouseEvent>>,
) -> Element {
    let busy_text = if busy_label.is_empty() { label.clone() } else { busy_label.to_owned() };
    rsx! {
        div { class: "contact-actions space-actions",
            if danger {
                button {
                    class: "button button-danger button-small",
                    r#type: if onclick.is_some() { "button" } else { "submit" },
                    disabled: busy,
                    onclick: move |event| {
                        if let Some(onclick) = onclick {
                            onclick.call(event);
                        }
                    },
                    if busy { "{busy_text}" } else { "{label}" }
                }
            } else {
                SaveButton { busy, dirty: !saved, label, busy_label: busy_text, small: true, onclick }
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

/// A popover dialog there's one of per page (or board), opened for one
/// thing at a time: which (`T`), and how many times it's been opened, so
/// each opening can start a fresh form. `Copy`, for contexts and handlers.
pub struct DialogSlot<T: 'static> {
    id: &'static str,
    state: Signal<(u64, Option<T>)>,
}

impl<T: 'static> Clone for DialogSlot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for DialogSlot<T> {}

impl<T: 'static> PartialEq for DialogSlot<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.state == other.state
    }
}

/// The `DialogSlot` for popover `id`, never opened yet.
pub fn use_dialog_slot<T: 'static>(id: &'static str) -> DialogSlot<T> {
    DialogSlot { id, state: use_signal(|| (0, None)) }
}

impl<T: 'static> DialogSlot<T> {
    /// Opens it for `value`, starting afresh.
    pub fn open(mut self, value: T) {
        let opened = self.state.peek().0 + 1;
        self.state.set((opened, Some(value)));
        show(self.id);
    }

    /// Closes it.
    pub fn close(self) {
        hide(self.id);
    }
}

impl<T: Clone + 'static> DialogSlot<T> {
    /// What it was last opened for (`None` before the first time), for
    /// its title.
    pub fn value(&self) -> Option<T> {
        self.state.read().1.clone()
    }

    /// `form` for what it was last opened for (nothing before the first
    /// time), keyed by the opening, so each opening starts with fresh
    /// hooks and signals.
    pub fn render(&self, form: impl FnOnce(T) -> Element) -> Element {
        let (opened, value) = self.state.read().clone();
        match value {
            Some(value) => crate::keyed(rsx! { Fragment { key: "{opened}", {form(value)} } }),
            None => rsx! {},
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
