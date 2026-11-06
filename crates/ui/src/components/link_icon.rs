use dioxus::prelude::*;

use models::user::link_icon_url;

/// For links whose site has no icon, or isn't saved yet. The icon route
/// answers with the same file for sites without one (see
/// `backend::routes::link_icons`).
pub(crate) const LINK_GLYPH: Asset = asset!("/assets/icons/link.svg");

/// A linked site's icon (see `backend::link_icons`), or a generic link glyph.
/// `domain` is `None` for a link that isn't saved yet: icons are only looked
/// up for sites someone has saved a link to.
#[component]
pub fn LinkIcon(domain: Option<String>, size: u32) -> Element {
    let mut failed = use_signal(|| false);
    // Another site deserves a fresh try.
    use_effect(use_reactive!(|domain| {
        let _ = domain;
        failed.set(false);
    }));

    let src = match &domain {
        Some(domain) if !failed() => link_icon_url(domain),
        _ => LINK_GLYPH.to_string(),
    };

    rsx! {
        img {
            class: "link-icon",
            src,
            alt: "",
            width: "{size}",
            height: "{size}",
            loading: "lazy",
            // Only a backstop: an error before the wasm loads isn't seen.
            onerror: move |_| failed.set(true),
        }
    }
}
