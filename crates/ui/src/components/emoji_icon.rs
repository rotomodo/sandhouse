//! Emoji as icons: a space's (in place of its kind's icon) or a page's (in
//! place of the page icon). Showing one, and choosing one, as a phone's
//! emoji keyboard does: a search over every emoji, tabs for Unicode's
//! groups (and a few suggested for icons), and a way back to the usual icon.

use dioxus::prelude::*;

use models::space::{EMOJI_CHOICES, clean_emoji};

use super::{
    ErrorLine,
    emoji::{self, GROUPS},
    icon::{self, Icon},
};

/// The most a search lists; typing on narrows it.
const SEARCH_LIMIT: usize = 160;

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

/// Every emoji to choose from: searched by name or shortcode, or by
/// group on tabs (the first, before any is picked, is `suggested`: some for
/// icons, unless the caller has others), and, if `current` is an emoji, a
/// button saying `reset` that goes back to the usual icon. An emoji pasted
/// into the search is offered too, so any emoji works, even one too new for
/// the list. `onpick` hears the one chosen, or `None` for the usual icon.
#[component]
pub fn EmojiPicker(
    current: Option<String>,
    reset: String,
    onpick: EventHandler<Option<String>>,
    #[props(default = EMOJI_CHOICES)] suggested: &'static [&'static str],
) -> Element {
    let mut query = use_signal(String::new);
    // None: the suggestions; Some(i): GROUPS[i].
    let mut tab = use_signal(|| None::<usize>);
    let mut error = use_signal(|| None::<String>);
    let mut pick = move |picked: String| {
        query.set(String::new());
        error.set(None);
        onpick.call(Some(picked));
    };

    // What the grid shows: (emoji, its name).
    let searching = !query().trim().is_empty();
    let choices: Vec<(String, String)> = if searching {
        let typed = query();
        let mut found: Vec<(String, String)> =
            emoji::find(&typed, SEARCH_LIMIT).into_iter().map(|e| (e.as_str().to_owned(), e.name().to_owned())).collect();
        // A pasted emoji (no letters in it) is a choice of its own.
        if let Ok(pasted) = clean_emoji(&typed)
            && !found.iter().any(|(e, _)| *e == pasted)
        {
            found.insert(0, (pasted, "Pasted".to_owned()));
        }
        found
    } else {
        match tab() {
            None => suggested
                .iter()
                .map(|e| (e.to_string(), emojis::get(e).map(|found| found.name().to_owned()).unwrap_or_default()))
                .collect(),
            Some(i) => emoji::in_group(GROUPS[i].0).map(|e| (e.as_str().to_owned(), e.name().to_owned())).collect(),
        }
    };
    let first = choices.first().map(|(e, _)| e.clone());

    rsx! {
        div { class: "emoji-picker",
            input {
                class: "emoji-search",
                r#type: "search",
                placeholder: "Search emoji",
                "aria-label": "Search emoji",
                autocomplete: "off",
                // Shown in a popover, it's focused as that opens.
                autofocus: true,
                value: "{query}",
                oninput: move |event| {
                    error.set(None);
                    query.set(event.value());
                },
                onkeydown: move |event| {
                    // Enter takes the best match, and never sends the form
                    // the picker sits in (the space dialog).
                    if event.key() == Key::Named(NamedKey::Enter) {
                        event.prevent_default();
                        match first.clone() {
                            Some(found) => pick(found),
                            None if searching => error.set(Some("No emoji matches that".into())),
                            None => {}
                        }
                    }
                },
            }
            if !searching {
                div { class: "emoji-tabs", role: "tablist", "aria-label": "Emoji groups",
                    button {
                        class: "emoji-tab",
                        r#type: "button",
                        role: "tab",
                        title: "Suggested",
                        "aria-label": "Suggested",
                        "aria-selected": tab().is_none(),
                        onclick: move |_| tab.set(None),
                        "⭐"
                    }
                    for (i, (_, label, stands_for)) in GROUPS.iter().enumerate() {
                        button {
                            key: "{label}",
                            class: "emoji-tab",
                            r#type: "button",
                            role: "tab",
                            title: "{label}",
                            "aria-label": "{label}",
                            "aria-selected": tab() == Some(i),
                            onclick: move |_| tab.set(Some(i)),
                            "{stands_for}"
                        }
                    }
                }
            }
            div { class: "emoji-scroll",
                if choices.is_empty() {
                    p { class: "emoji-none", "No emoji matches “{query}”." }
                }
                div { class: "emoji-grid", role: "listbox", "aria-label": "Emoji",
                    for (choice, name) in choices {
                        button {
                            key: "{choice}",
                            class: if current.as_deref() == Some(choice.as_str()) { "emoji-choice emoji-choice-on" } else { "emoji-choice" },
                            r#type: "button",
                            role: "option",
                            title: "{name}",
                            "aria-label": "{name}",
                            "aria-selected": current.as_deref() == Some(choice.as_str()),
                            onclick: {
                                let choice = choice.clone();
                                move |_| pick(choice.clone())
                            },
                            "{choice}"
                        }
                    }
                }
            }
            if current.is_some() {
                div { class: "emoji-foot",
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
