//! The Preferences section: how the site looks for you, the emails you
//! get (`EmailSection`), and in the apps which boards are kept on this
//! device (`DeviceSection`).

use dioxus::prelude::*;

use crate::{
    cache::loaded,
    components::{ErrorLine, use_mutation},
    error_text,
    latest::use_latest,
    use_appearance,
};
use models::theme::{Appearance, ColorScheme, TextSize, Theme};

#[component]
pub fn Preferences() -> Element {
    rsx! {
        header { class: "account-section-head",
            h1 { "Preferences" }
            p { "How SandHouse looks for you on every device." }
        }
        AppearanceSection {}
        EmailSection {}
        DeviceSection {}
    }
}

/// The apps keep every board you're on, on this device (`device_docs`):
/// each with the room it takes, to take off it. It comes back, and syncs
/// again, once it's opened.
#[cfg(feature = "native")]
#[component]
fn DeviceSection() -> Element {
    let docs = crate::device_docs::use_device_docs();
    let my_boards = crate::shell::use_my_boards();
    // Read again after each removal.
    let mut kept = use_signal(crate::device_docs::kept);
    let name = move |board: uuid::Uuid| {
        my_boards
            .boards
            .read()
            .as_ref()
            .and_then(|mine| mine.boards.iter().find(|found| found.id == board).map(|found| found.name.clone()))
            .unwrap_or_else(|| "A board you've left".to_owned())
    };
    rsx! {
        section { class: "card", "aria-labelledby": "device-heading",
            h2 { id: "device-heading", "On this device" }
            if kept.read().is_empty() {
                p { class: "form-hint", "Nothing yet." }
            }
            ul { class: "token-list",
                for found in kept() {
                    li { key: "{found.board}", class: "token-row",
                        div { class: "token-info",
                            p { class: "token-name", "{name(found.board)}" }
                            p { class: "token-meta", "{models::files::size_label(found.bytes as i64)}" }
                        }
                        button {
                            class: "button button-ghost button-small",
                            r#type: "button",
                            onclick: move |_| {
                                docs.drop_board(found.board);
                                kept.set(crate::device_docs::kept());
                            },
                            "Remove from this device"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(not(feature = "native"))]
#[component]
fn DeviceSection() -> Element {
    rsx! {}
}

/// Emails about inbox notifications left unopened for a day; the
/// unsubscribe link in them turns this off too.
#[component]
fn EmailSection() -> Element {
    let fetched = use_resource(|| async { api::account::inbox_emails().await.map_err(|err| error_text(&err)) });
    let mut on = use_signal(|| None::<bool>);
    let saving = use_mutation();
    let fetched_on = match loaded(fetched, "load your email settings") {
        Ok(enabled) => enabled,
        Err(shown) => return shown,
    };
    let checked = on().unwrap_or(fetched_on);
    rsx! {
        section { class: "card", "aria-labelledby": "email-heading",
            h2 { id: "email-heading", "Email" }
            label { class: "match-check",
                input {
                    r#type: "checkbox",
                    checked,
                    disabled: saving.busy(),
                    onchange: move |evt| {
                        let next = evt.checked();
                        saving.run_as("save that", api::account::set_inbox_emails(next), move |()| on.set(Some(next)));
                    },
                }
                span { "Email me about notifications I haven't opened in a day" }
            }
            ErrorLine { error: saving.error() }
        }
    }
}

#[component]
fn AppearanceSection() -> Element {
    let mut appearance = use_appearance();
    let mut error = use_signal(|| None::<String>);
    let saves = use_latest();
    // Restyle now; saving can catch up, and puts it back if it fails. Only
    // the last choice's answer counts: an older one failing late would put
    // back what was before it, over what's been picked since.
    let mut choose = move |next: Appearance| {
        let before = appearance();
        appearance.set(next);
        let this = saves.start();
        spawn(async move {
            let saved = api::account::set_appearance(next).await;
            if !saves.is_latest(this) {
                return;
            }
            match saved {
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
