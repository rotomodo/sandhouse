//! Finding emoji: every one in Unicode, by name and by GitHub's shortcodes
//! (the `emojis` crate), in Unicode's groups. Shared by the editor's picker
//! (`/emoji`, or `:` and a couple of letters: `:ta` finds 🎉 by its
//! shortcode, `tada`) and the icon picker (`EmojiPicker`).

use emojis::{Emoji, Group};

/// The most the editor's menu lists at once; typing on narrows it.
pub const MENU_LIMIT: usize = 40;

/// The emoji `query` finds, best first, at most `limit` of them: a
/// shortcode that's exactly it, then shortcodes starting with it, names
/// starting with it, and any shortcode or name with a word that does. An
/// empty query lists them in Unicode's order (smileys first).
pub fn find(query: &str, limit: usize) -> Vec<&'static Emoji> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return emojis::iter().take(limit).collect();
    }
    let mut ranked: Vec<(u8, &'static Emoji)> = emojis::iter().filter_map(|emoji| rank(emoji, &query).map(|rank| (rank, emoji))).collect();
    // Stable, so each rank keeps Unicode's order.
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().take(limit).map(|(_, emoji)| emoji).collect()
}

/// Unicode's groups, in its order, each with a short name and the emoji
/// standing for it on the picker's tabs.
pub const GROUPS: &[(Group, &str, &str)] = &[
    (Group::SmileysAndEmotion, "Smileys", "😀"),
    (Group::PeopleAndBody, "People", "👋"),
    (Group::AnimalsAndNature, "Animals and nature", "🌿"),
    (Group::FoodAndDrink, "Food and drink", "🍔"),
    (Group::TravelAndPlaces, "Travel and places", "✈️"),
    (Group::Activities, "Activities", "⚽"),
    (Group::Objects, "Objects", "💡"),
    (Group::Symbols, "Symbols", "🔣"),
    (Group::Flags, "Flags", "🏁"),
];

/// Every emoji in a group, in Unicode's order (default skin tone).
pub fn in_group(group: Group) -> impl Iterator<Item = &'static Emoji> {
    group.emojis()
}

fn rank(emoji: &Emoji, query: &str) -> Option<u8> {
    let name = emoji.name().to_lowercase();
    if emoji.shortcodes().any(|code| code == query) {
        Some(0)
    } else if emoji.shortcodes().any(|code| code.starts_with(query)) {
        Some(1)
    } else if name.starts_with(query) {
        Some(2)
    } else if emoji.shortcodes().flat_map(|code| code.split(['_', '-'])).chain(name.split([' ', '-', ':'])).any(|word| word.starts_with(query)) {
        Some(3)
    } else {
        None
    }
}

/// The emoji a whole shortcode stands for: `tada` is 🎉.
pub fn by_shortcode(code: &str) -> Option<&'static Emoji> {
    emojis::get_by_shortcode(&code.to_lowercase())
}

/// What's typed after a `:` can be a shortcode being looked up: letters,
/// digits, `_`, `+` and `-` (as in `+1`), nothing else.
pub fn is_query(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcodes_come_first() {
        assert_eq!(find("tada", MENU_LIMIT).first().map(|e| e.as_str()), Some("🎉"));
        assert_eq!(find("+1", MENU_LIMIT).first().map(|e| e.as_str()), Some("👍"));
        // Started words find them too, by shortcode or name.
        assert!(find("thumbs", MENU_LIMIT).iter().any(|e| e.as_str() == "👍"));
        assert!(find("flamin", MENU_LIMIT).iter().any(|e| e.as_str() == "🦩"));
        assert!(find("TA", MENU_LIMIT).len() <= MENU_LIMIT);
        assert!(find("zzzzqq", MENU_LIMIT).is_empty());
    }

    #[test]
    fn nothing_typed_lists_smileys() {
        let first = find("", MENU_LIMIT);
        assert_eq!(first.len(), MENU_LIMIT);
        assert_eq!(first[0].as_str(), "😀");
    }

    #[test]
    fn the_groups_cover_every_emoji() {
        let grouped: usize = GROUPS.iter().map(|(group, ..)| in_group(*group).count()).sum();
        assert_eq!(grouped, emojis::iter().count());
        // Each tab's emoji is in its own group.
        for (group, _, tab) in GROUPS {
            assert_eq!(emojis::get(tab).map(|e| e.group()), Some(*group), "{tab}");
        }
    }

    #[test]
    fn every_emoji_makes_an_icon() {
        // The icon picker offers them all, and the server checks each pick.
        for emoji in emojis::iter() {
            assert!(models::space::clean_emoji(emoji.as_str()).is_ok(), "{}", emoji.as_str());
        }
    }

    #[test]
    fn whole_shortcodes_and_queries() {
        assert_eq!(by_shortcode("tada").map(|e| e.as_str()), Some("🎉"));
        assert_eq!(by_shortcode("Heart").map(|e| e.as_str()), Some("❤️"));
        assert!(by_shortcode("no_such_thing").is_none());
        assert!(is_query("thumbs_up") && is_query("+1") && is_query(""));
        assert!(!is_query("ta da") && !is_query("a:b"));
    }
}
