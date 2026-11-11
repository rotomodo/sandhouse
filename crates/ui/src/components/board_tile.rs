use dioxus::prelude::*;
use uuid::Uuid;

use models::board::tile_color;

/// A board's square: its picture if it has one, else its initials on the
/// color its settings picked, or one picked by its id, so a board looks
/// the same everywhere it shows up. A `--tile-size` set around it in CSS
/// wins over `size` (the rail's, `shell.css`).
#[component]
pub fn BoardTile(
    id: Uuid,
    name: String,
    #[props(default = 40)] size: u32,
    #[props(default)] image: Option<String>,
    #[props(default)] color: Option<i16>,
) -> Element {
    let color = tile_color(id, color);
    let side = format!("var(--tile-size, {size}px)");
    if let Some(url) = image {
        return rsx! {
            img {
                class: "board-tile board-tile-image",
                src: "{url}",
                alt: "",
                width: "{size}",
                height: "{size}",
                style: "width: {side}; height: {side};",
                "aria-hidden": "true",
            }
        };
    }
    rsx! {
        span {
            class: "board-tile board-tile-{color}",
            style: "width: {side}; height: {side}; font-size: calc({side} * 0.4);",
            "aria-hidden": "true",
            "{initials(&name)}"
        }
    }
}

/// Up to two letters: the first letters of the first two words.
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_skip_punctuation() {
        assert_eq!(initials("Co-op puzzle game"), "CP");
        assert_eq!(initials("  \"zine\" "), "Z");
        assert_eq!(initials(""), "");
    }
}
