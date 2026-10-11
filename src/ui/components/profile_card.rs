use chrono::{DateTime, Utc};
use dioxus::prelude::*;

use crate::{models::user::link_domain, ui::components::LinkIcon};

/// Someone's profile in the shape everyone sees it. The public page
/// (`/u/<handle>`) fills the slots with what's saved; the account page's
/// Profile section fills the same slots with editors, so you edit your
/// profile as it will look.
#[component]
pub fn ProfileCard(
    avatar: Element,
    name: Element,
    meta: Element,
    bio: Element,
    links: Element,
    actions: Element,
) -> Element {
    rsx! {
        section { class: "profile-card",
            div { class: "profile-banner", "aria-hidden": "true" }
            div { class: "profile-top",
                div { class: "profile-avatar", {avatar} }
                div { class: "profile-actions", {actions} }
            }
            div { class: "profile-body",
                div { class: "profile-name", {name} }
                div { class: "profile-meta", {meta} }
                div { class: "profile-bio", {bio} }
                {links}
            }
        }
    }
}

/// Saved links, each with its site's icon, opening in a new tab.
#[component]
pub fn ProfileLinks(links: Vec<String>) -> Element {
    if links.is_empty() {
        return rsx! {};
    }
    rsx! {
        ul { class: "profile-links",
            for link in links {
                li { key: "{link}",
                    a {
                        class: "profile-link",
                        href: "{link}",
                        title: "{link}",
                        target: "_blank",
                        // Links people typed: no referrer, no opener, and no
                        // ranking credit for whatever they point at.
                        rel: "noopener noreferrer nofollow ugc",
                        LinkIcon { domain: link_domain(&link), size: 16 }
                        span { "{link_label(&link)}" }
                    }
                }
            }
        }
    }
}

/// A link as it reads on a profile: `github.com/maya` for
/// `https://www.github.com/maya/`.
pub fn link_label(link: &str) -> String {
    let rest = link.split_once("://").map_or(link, |(_, rest)| rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.trim_end_matches('/');
    match rest.char_indices().nth(48) {
        Some((cut, _)) => format!("{}…", &rest[..cut]),
        None => rest.to_owned(),
    }
}

/// "Joined September 2026".
pub fn joined(at: DateTime<Utc>) -> String {
    at.format("Joined %B %Y").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_labels() {
        assert_eq!(link_label("https://www.github.com/maya/"), "github.com/maya");
        assert_eq!(link_label("https://priya.example/notes?x=1"), "priya.example/notes?x=1");
        assert!(link_label(&format!("https://a.test/{}", "x".repeat(80))).ends_with('…'));
    }
}
