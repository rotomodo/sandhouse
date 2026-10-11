//! The Preferences section: how the site looks for you.

use dioxus::prelude::*;

use crate::{
    api,
    models::account::Theme,
    ui::{error_text, use_theme},
};

#[component]
pub fn Preferences() -> Element {
    rsx! {
        header { class: "account-section-head",
            h1 { "Preferences" }
            p { "How SandHouse looks for you, on every device you sign in on." }
        }
        AppearanceSection {}
    }
}

#[component]
fn AppearanceSection() -> Element {
    let mut theme = use_theme();
    let mut error = use_signal(|| None::<String>);

    rsx! {
        section { class: "card", "aria-labelledby": "appearance-heading",
            h2 { id: "appearance-heading", "Appearance" }
            fieldset { class: "theme-options",
                legend { class: "form-hint", "Theme" }
                for option in Theme::ALL {
                    label { key: "{option.slug()}", class: "theme-option",
                        input {
                            r#type: "radio",
                            name: "theme",
                            value: option.slug(),
                            checked: theme() == option,
                            onchange: move |_| {
                                // Restyle now; saving can catch up.
                                let before = theme();
                                theme.set(option);
                                spawn(async move {
                                    match api::account::set_theme(option).await {
                                        Ok(()) => error.set(None),
                                        Err(err) => {
                                            theme.set(before);
                                            error.set(Some(error_text(&err)));
                                        }
                                    }
                                });
                            },
                        }
                        ThemeSwatch { theme: option }
                        span { "{option.label()}" }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "Couldn't save your theme: {err}" }
            }
        }
    }
}

/// A tiny page in the theme's colors. "Match system" shows half of each.
#[component]
fn ThemeSwatch(theme: Theme) -> Element {
    let schemes: &[&str] = match theme {
        Theme::System => &["light", "dark"],
        Theme::Light => &["light"],
        Theme::Dark => &["dark"],
    };
    rsx! {
        span { class: "theme-swatch", "aria-hidden": "true",
            for scheme in schemes {
                span { key: "{scheme}", class: "theme-swatch-half", "data-scheme": *scheme,
                    span { class: "theme-swatch-bar" }
                    span { class: "theme-swatch-dot" }
                }
            }
        }
    }
}
