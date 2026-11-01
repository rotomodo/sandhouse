//! Emoji as icons: a space's (in place of its kind's icon) or a page's (in
//! place of the page icon). Showing one, and choosing one: the common ones
//! to click, a field for any other, and a way back to the usual icon.

use dioxus::prelude::*;

use models::space::{EMOJI_CHOICES, clean_emoji};

use super::{
    ErrorLine,
    icon::{self, Icon},
};

/// A page's emoji, or the page icon if it has none.
#[component]
pub fn PageIcon(emoji: Option<String>, #[props(default = 16)] size: u32) -> Element {
    rsx! {
        match emoji {
            Some(emoji) => rsx! {
                span { class: "space-emoji", style: "font-size: {size * 7 / 8}px; width: {size}px; height: {size}px;", "aria-hidden": "true", "{emoji}" }
            },
            None => rsx! { Icon { paths: icon::PAGE, size } },
        }
    }
}

/// The emoji to choose from, a field for any other, and, if `current` is
/// an emoji, a button saying `reset` that goes back to the usual icon.
/// `onpick` hears the one chosen, or `None` for the usual icon.
#[component]
pub fn EmojiPicker(current: Option<String>, reset: String, onpick: EventHandler<Option<String>>) -> Element {
    let mut typed = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut use_typed = move || {
        let cleaned = clean_emoji(&typed.peek());
        match cleaned {
            Ok(picked) => {
                typed.set(String::new());
                error.set(None);
                onpick.call(Some(picked));
            }
            Err(err) => error.set(Some(capitalized(&err))),
        }
    };
    rsx! {
        div { class: "emoji-picker",
            div { class: "emoji-grid", role: "listbox", "aria-label": "Emoji",
                for choice in EMOJI_CHOICES.iter().copied() {
                    button {
                        key: "{choice}",
                        class: if current.as_deref() == Some(choice) { "emoji-choice emoji-choice-on" } else { "emoji-choice" },
                        r#type: "button",
                        role: "option",
                        "aria-selected": current.as_deref() == Some(choice),
                        onclick: move |_| onpick.call(Some(choice.to_owned())),
                        "{choice}"
                    }
                }
            }
            div { class: "emoji-other",
                input {
                    r#type: "text",
                    placeholder: "Or paste any emoji",
                    "aria-label": "Any other emoji",
                    value: "{typed}",
                    oninput: move |event| typed.set(event.value()),
                    onkeydown: move |event| {
                        if event.key() == Key::Enter {
                            event.prevent_default();
                            use_typed();
                        }
                    },
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| use_typed(), "Use it" }
                if current.is_some() {
                    button {
                        class: "button button-ghost button-small",
                        r#type: "button",
                        onclick: move |_| onpick.call(None),
                        "{reset}"
                    }
                }
            }
            ErrorLine { error: error() }
        }
    }
}

/// Errors read as lowercase phrases; on their own in a form, they start
/// with a capital.
pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
