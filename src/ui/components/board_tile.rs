use dioxus::prelude::*;
use uuid::Uuid;

/// A board's square: its initials on a color picked by its id, so a board
/// looks the same everywhere it shows up.
#[component]
pub fn BoardTile(id: Uuid, name: String, #[props(default = 40)] size: u32) -> Element {
    let color = id.as_u128() % 6;
    let font = size * 2 / 5;
    rsx! {
        span {
            class: "board-tile board-tile-{color}",
            style: "width: {size}px; height: {size}px; font-size: {font}px;",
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
