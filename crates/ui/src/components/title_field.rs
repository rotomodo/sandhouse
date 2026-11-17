//! Renaming something in place: a box with its title, focused and
//! selected, where a list or header showed the title.

use dioxus::prelude::*;

use models::space::check_title;

/// A box to type a new title in, focused with its text selected: Enter or
/// clicking away saves (`Some`, if it changed and passes `check_title` at
/// `max` characters), Esc doesn't (`None`).
#[component]
pub fn TitleField(
    title: String,
    /// What it's the title of, for its label: "Diagram title".
    label: &'static str,
    max: usize,
    #[props(default = "dg-title-input")] class: &'static str,
    /// Shown while it's empty ("Untitled").
    #[props(default)]
    placeholder: &'static str,
    /// An empty title saves too (a page's, shown as `placeholder`).
    #[props(default)]
    allow_empty: bool,
    on_done: EventHandler<Option<String>>,
) -> Element {
    let mut draft = use_signal(|| title.clone());
    let mut finished = use_signal(|| false);
    let original = use_signal(|| title.clone());
    let mut finish = move |save: bool| {
        if finished() {
            return;
        }
        finished.set(true);
        let next = draft.peek().trim().to_owned();
        let fits = if allow_empty { next.chars().count() <= max } else { check_title(&next, max).is_ok() };
        if save && next != *original.peek() && fits {
            on_done.call(Some(next));
        } else {
            on_done.call(None);
        }
    };
    rsx! {
        input {
            class,
            "aria-label": label,
            placeholder,
            maxlength: max as i64,
            value: "{draft}",
            oninput: move |event| draft.set(event.value()),
            onkeydown: move |event| match event.key() {
                Key::Named(NamedKey::Enter) => {
                    event.prevent_default();
                    finish(true);
                }
                Key::Named(NamedKey::Escape) => finish(false),
                _ => {}
            },
            onblur: move |_| finish(true),
            // Inside a link (a card's), typing and clicking stay here.
            onclick: move |event| {
                event.prevent_default();
                event.stop_propagation();
            },
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
                document::eval("document.activeElement?.select?.();");
            },
        }
    }
}
