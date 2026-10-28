use dioxus::prelude::*;

use crate::ui::Route;

/// The ant (`assets/icons/logo.svg`): the brand mark, and the tab icon.
pub const LOGO: Asset = asset!("/assets/icons/logo.svg");
/// The short line: what a shared link to the site says under its name,
/// and the footer.
pub const TAGLINE: &str = "Find collaborators";
/// The site's tab and search-result title: the name, then the tagline.
pub const TITLE: &str = "SandHouse · Find collaborators";
/// What SandHouse is, for search results and answer engines: Discover's
/// description (it's the home page) and About's. One sentence that says
/// what it is and for what, in the words people search with. At most
/// `DESCRIPTION_CHARS`.
pub const DESCRIPTION: &str = "SandHouse is where people find collaborators for projects: research, games, apps; then build it in a shared space: chat, notes, wikis, todos, slides, and more.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::components::DESCRIPTION_CHARS;

    #[test]
    fn the_title_is_the_tagline_and_the_description_fits_results() {
        assert!(TITLE.ends_with(TAGLINE));
        assert!(DESCRIPTION.chars().count() <= DESCRIPTION_CHARS, "{}", DESCRIPTION.chars().count());
    }
}

/// The SandHouse mark, linking home. The ant is drawn as a mask over the
/// text color (see brand.css), so it follows the theme.
#[component]
pub fn Brand() -> Element {
    rsx! {
        Link { class: "brand", to: Route::discover(),
            span {
                class: "brand-mark",
                "aria-hidden": "true",
                style: "-webkit-mask-image: url({LOGO}); mask-image: url({LOGO});",
            }
            span { class: "brand-name", "SandHouse" }
        }
    }
}
