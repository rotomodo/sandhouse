//! The Preferences section: how the site looks for you.

use dioxus::prelude::*;

use models::theme::{Appearance, ColorScheme, TextSize, Theme};
use crate::{error_text, use_appearance};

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
    let mut appearance = use_appearance();
    let mut error = use_signal(|| None::<String>);
    // Restyle now; saving can catch up, and puts it back if it fails.
    let mut choose = move |next: Appearance| {
        let before = appearance();
        appearance.set(next);
        spawn(async move {
            match api::account::set_appearance(next).await {
                Ok(()) => error.set(None),
                Err(err) => {
                    appearance.set(before);
                    error.set(Some(error_text(&err)));
                }
            }
        });
    };
    let current = appearance();

    rsx! {
        section { class: "card", "aria-labelledby": "appearance-heading",
            h2 { id: "appearance-heading", "Appearance" }
            fieldset { class: "theme-options",
                legend { class: "form-hint", "Theme" }
                for theme in Theme::ALL {
                    label { key: "{theme.slug()}", class: "theme-option",
                        input {
                            r#type: "radio",
                            name: "color-theme",
                            value: theme.slug(),
                            checked: current.theme == theme,
                            onchange: move |_| choose(Appearance { theme, ..appearance() }),
                        }
                        ThemeSwatch { theme }
                        span { class: "theme-option-text",
                            span { "{theme.label()}" }
                            span { class: "theme-option-note", "{theme.description()}" }
                        }
                    }
                }
            }
            fieldset { class: "theme-options",
                legend { class: "form-hint", "Light or dark" }
                for scheme in ColorScheme::ALL {
                    label { key: "{scheme.slug()}", class: "theme-option",
                        input {
                            r#type: "radio",
                            name: "color-scheme",
                            value: scheme.slug(),
                            checked: current.scheme == scheme,
                            onchange: move |_| choose(Appearance { scheme, ..appearance() }),
                        }
                        SchemeSwatch { scheme }
                        span { "{scheme.label()}" }
                    }
                }
            }
            fieldset { class: "text-size-options",
                legend { class: "form-hint", "Text size" }
                for size in TextSize::ALL {
                    label { key: "{size.slug()}", class: "text-size-option",
                        input {
                            r#type: "radio",
                            name: "text-size",
                            value: size.slug(),
                            checked: current.text_size == size,
                            onchange: move |_| choose(Appearance { text_size: size, ..appearance() }),
                        }
                        // "Aa" as body text would be at that size, whatever
                        // the page's is now.
                        span { class: "text-size-sample", "aria-hidden": "true", style: "font-size: {15.0 * size.scale()}px;", "Aa" }
                        span { "{size.label()}" }
                    }
                }
            }
            if let Some(err) = error() {
                p { class: "form-error", role: "alert", "Couldn't save how SandHouse looks: {err}" }
            }
        }
    }
}

/// A tiny page in a theme's colors, light on the left and dark on the
/// right. Its tokens are set on it directly, since it's usually not the
/// page's theme.
#[component]
fn ThemeSwatch(theme: Theme) -> Element {
    let palette = theme.palette();
    rsx! {
        span { class: "theme-swatch", "aria-hidden": "true",
            for scheme in [ColorScheme::Light, ColorScheme::Dark] {
                span { key: "{scheme.slug()}", class: "theme-swatch-half", style: "{palette.inline(scheme)}",
                    span { class: "theme-swatch-bar" }
                    span { class: "theme-swatch-dot" }
                }
            }
        }
    }
}

/// A tiny page in the current theme, light or dark. "Match system" shows
/// half of each.
#[component]
fn SchemeSwatch(scheme: ColorScheme) -> Element {
    let schemes: &[&str] = match scheme {
        ColorScheme::System => &["light", "dark"],
        ColorScheme::Light => &["light"],
        ColorScheme::Dark => &["dark"],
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
