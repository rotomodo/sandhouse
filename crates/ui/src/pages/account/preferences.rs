//! The Preferences section: how the site looks for you.

use dioxus::prelude::*;

use models::account::Theme;
use crate::{error_text, use_theme};

#[component]
pub fn Preferences() -> Element {
    rsx! {
        header { class: "account-section-head",
            h1 { "Preferences" }
            p { "How SandHouse looks for you on every device." }
        }
        AppearanceSection {}
        AppIconSection {}
    }
}

/// The home screen icon, in the iOS app only (see `native::app_icon`).
/// Kept on the phone, not the account: it's iOS's own setting.
#[cfg(all(feature = "native", target_os = "ios"))]
#[component]
fn AppIconSection() -> Element {
    use crate::components::LOGO;
    use crate::native::app_icon::{self, ICONS};

    let mut current = use_signal(app_icon::current);
    let mut error = use_signal(|| None::<String>);

    rsx! {
        section { class: "card", "aria-labelledby": "app-icon-heading",
            h2 { id: "app-icon-heading", "App icon" }
            fieldset { class: "app-icon-options",
                legend { class: "form-hint", "The icon on this phone's home screen." }
                for icon in ICONS.iter() {
                    label { key: "{icon.label}", class: "app-icon-option",
                        input {
                            r#type: "radio",
                            name: "app-icon",
                            checked: current().as_deref() == icon.name,
                            onchange: move |_| {
                                spawn(async move {
                                    match app_icon::set(icon.name).await {
                                        Ok(()) => {
                                            current.set(icon.name.map(str::to_owned));
                                            error.set(None);
                                        }
                                        Err(err) => error.set(Some(err)),
                                    }
                                });
                            },
                        }
                        span {
                            class: "app-icon-preview",
                            "aria-hidden": "true",
                            style: "background: {icon.background};",
                            span {
                                class: "app-icon-ant",
                                style: "background: {icon.ant}; -webkit-mask-image: url({LOGO}); mask-image: url({LOGO});",
                            }
                        }
                        span { "{icon.label}" }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "Couldn't change the icon: {err}" }
            }
        }
    }
}

#[cfg(not(all(feature = "native", target_os = "ios")))]
#[component]
fn AppIconSection() -> Element {
    rsx! {}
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
