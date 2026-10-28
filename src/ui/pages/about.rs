//! What SandHouse is (`/about`), linked from the footer and from Discover's
//! heading for newcomers. The text is `about.md`, beside this file; keep it
//! in step with what the site does (the kinds of post on offer, what a
//! public board shows) and with the terms.

use dioxus::prelude::*;

use crate::ui::{
    Route, address,
    components::{DESCRIPTION, Footer, Markdown, PageMeta, TopBar},
};

const ABOUT: &str = include_str!("about.md");

#[component]
pub fn About() -> Element {
    rsx! {
        PageMeta { title: "About SandHouse", description: DESCRIPTION, path: address(&Route::About {}) }
        TopBar {}
        main { class: "legal-page",
            Markdown { source: ABOUT }
        }
        Footer {}
    }
}

#[cfg(test)]
mod tests {
    use super::ABOUT;
    use crate::ui::pages::help_slugs;

    /// Its links to the help centre name articles that exist.
    #[test]
    fn help_links_go_to_articles() {
        let slugs: Vec<_> = help_slugs().collect();
        for link in ABOUT.split("](/docs/").skip(1) {
            let slug = &link[..link.find(')').unwrap()];
            assert!(slugs.contains(&slug), "no help article {slug}");
        }
    }
}
