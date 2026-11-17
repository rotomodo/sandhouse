//! A button that's only an icon: what it does is its hover title and what
//! screen readers say.

use dioxus::prelude::*;

use super::icon::Icon;

/// `icon` in a `type="button"`, titled and labelled `label`. Anything else
/// a button takes (`disabled`, `"aria-pressed"`, `"popovertarget"`, …)
/// goes on it as given.
#[component]
pub fn IconButton(
    /// What it does: "Edit message".
    #[props(into)]
    label: String,
    icon: &'static [&'static str],
    #[props(default = 16)] size: u32,
    #[props(default, into)] class: String,
    onclick: Option<EventHandler<MouseEvent>>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
) -> Element {
    rsx! {
        button {
            class,
            r#type: "button",
            title: "{label}",
            "aria-label": "{label}",
            onclick: move |event| {
                if let Some(onclick) = onclick {
                    onclick.call(event);
                }
            },
            ..attributes,
            Icon { paths: icon, size }
        }
    }
}
