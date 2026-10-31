//! Project spaces: what a board holds besides its channels. A board starts
//! with none; members add them from the overview (or the side panel), each
//! one of a few kinds, with a title and, if they like, an emoji in place of
//! the kind's icon. A board can have several of a kind.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{slug::slug_enum, user::PublicUser};

slug_enum! {
    /// What a space is. `ALL` is in the order the new space dialog offers
    /// them.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    #[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "space_kind", rename_all = "lowercase"))]
    pub enum SpaceKind {
        /// Markdown notes that nest, Notion style.
        Pages = "pages" {
            label: "Pages",
            description: "Notes, plans and docs.",
        },
        /// Work items, as a list or a kanban.
        Todo = "todo" {
            label: "Todo board",
            description: "Create work items, and track progress.",
        },
        /// Pages read like a docs site, linking to each other, and publishable.
        Wiki = "wiki" {
            label: "Wiki",
            description: "In-depth pages that link to each other, and can be made public.",
        },
        /// Flash card decks to learn from together, and notes.
        Study = "study" {
            label: "Study",
            description: "Flash card decks, quizzes and notes for group study.",
        },
        /// Boxes and arrows on a canvas, draw.io style.
        Diagram = "diagram" {
            label: "Diagrams",
            description: "Flowcharts, maps, and sketches.",
        },
        /// Slide decks, laid out in Markdown, presented with the board
        /// following along.
        Slides = "slides" {
            label: "Slides",
            description: "Presentations and slide decks.",
        },
        /// A small web app the board writes itself (one HTML file), run in a
        /// sandboxed frame, with somewhere to keep what it saves.
        App = "app" {
            label: "Custom app",
            description: "A small app of your own, written in HTML.",
        },
    }
}

impl SpaceKind {
    /// What a new space of this kind is called unless someone names it:
    /// the kind's label ("Wiki"), numbered when the board already has one
    /// by that name ("Wiki 2").
    pub fn default_title(self, taken: &[Space]) -> String {
        let base = self.label();
        let used = |title: &str| taken.iter().any(|space| space.title.eq_ignore_ascii_case(title));
        if !used(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base} {n}")).find(|title| !used(title)).unwrap_or_else(|| base.to_owned())
    }

    /// What the title box suggests.
    pub fn placeholder(self) -> &'static str {
        match self {
            SpaceKind::Pages => "Meeting notes",
            SpaceKind::Todo => "Launch checklist",
            SpaceKind::Wiki => "Handbook",
            SpaceKind::Study => "Biology final",
            SpaceKind::Diagram => "Architecture",
            SpaceKind::Slides => "Pitch deck",
            SpaceKind::App => "Scoreboard",
        }
    }

    // What differs by kind. Each is a `match` with no `_` arm, so a new kind
    // doesn't build until it's answered every one of these (and the other
    // matches on `SpaceKind`: its view in `ui/pages/board/space.rs`, its
    // icon in `icon::space_kind`, `Space::summary`).

    /// Whether it's made of pages (`board_pages`): pages and wikis, and
    /// study spaces for their notes. (The server's queries name these
    /// kinds too: `db::pages`.)
    pub fn has_pages(self) -> bool {
        match self {
            SpaceKind::Pages | SpaceKind::Wiki | SpaceKind::Study => true,
            SpaceKind::Todo | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::App => false,
        }
    }

    /// Whether the side panel shows its pages as a tree under it, with a +
    /// for a new one. Not study spaces: their notes live on the space's
    /// own page.
    pub fn has_page_tree(self) -> bool {
        match self {
            SpaceKind::Pages | SpaceKind::Wiki => true,
            SpaceKind::Todo | SpaceKind::Study | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::App => false,
        }
    }

    /// Whether that tree starts open. Wikis start closed (they have their
    /// own contents); either opens when one of its pages is open.
    pub fn starts_expanded(self) -> bool {
        match self {
            SpaceKind::Pages => true,
            SpaceKind::Wiki | SpaceKind::Todo | SpaceKind::Study | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::App => false,
        }
    }

    /// Whether it can be made public, for anyone with the link: its pages
    /// (`/w/<space>`), diagrams, presentations or decks. Not todo boards
    /// (who's doing what is the board's business), plain pages or apps.
    /// (The database checks the same kinds: `spaces_public_kinds`.)
    pub fn can_be_public(self) -> bool {
        match self {
            SpaceKind::Wiki | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::Study => true,
            SpaceKind::Pages | SpaceKind::Todo | SpaceKind::App => false,
        }
    }

    /// Whether its pages read like a docs site: they open in the reader and
    /// their `[[links]]` resolve to each other.
    pub fn reads_as_wiki(self) -> bool {
        match self {
            SpaceKind::Wiki => true,
            SpaceKind::Pages | SpaceKind::Todo | SpaceKind::Study | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::App => false,
        }
    }
}

/// A space, as the side panel and the overview show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: Uuid,
    pub board_id: Uuid,
    pub kind: SpaceKind,
    pub title: String,
    /// Shown in place of the kind's icon.
    pub emoji: Option<String>,
    /// Readable by anyone with the link (`SpaceKind::can_be_public`).
    pub is_public: bool,
    /// Only its creator sees it (`created_by`): personal notes in a shared
    /// board. Any member can add one; only the creator can make a shared
    /// space private, and sharing it again takes `Permission::Spaces`.
    pub private: bool,
    /// Only these members see it (`Visibility::Members`), in no particular
    /// order; `None` for any other space.
    #[serde(default)]
    pub members: Option<Vec<Uuid>>,
    /// Who added it, if they still have an account.
    pub created_by: Option<Uuid>,
    /// What's in it, for the overview: pages (pages and wikis), open work
    /// items (todo boards), decks (study), diagrams, presentations, or for an app, 1 once
    /// it's been written.
    pub count: i64,
}

impl Space {
    pub const MAX_TITLE: usize = 80;

    /// Who sees it.
    pub fn visibility(&self) -> Visibility {
        match (&self.members, self.private, self.is_public) {
            (Some(members), _, _) => Visibility::Members(members.clone()),
            (None, true, _) => Visibility::Private,
            (None, false, true) => Visibility::Public,
            (None, false, false) => Visibility::Board,
        }
    }

    /// Checks a trimmed title. The browser and the server both run it.
    pub fn validate_title(title: &str) -> Result<(), String> {
        if title.is_empty() {
            return Err("give it a title".into());
        }
        if title.chars().count() > Self::MAX_TITLE {
            return Err(format!("titles are at most {} characters", Self::MAX_TITLE));
        }
        Ok(())
    }

    /// What the overview says is in it.
    pub fn summary(&self) -> String {
        let n = self.count;
        let (one, many) = match self.kind {
            SpaceKind::Pages | SpaceKind::Wiki => ("page", "pages"),
            SpaceKind::Todo => ("open work item", "open work items"),
            SpaceKind::Study => ("deck", "decks"),
            SpaceKind::Diagram => ("diagram", "diagrams"),
            SpaceKind::Slides => ("presentation", "presentations"),
            SpaceKind::App => {
                return if n == 0 { "Not written yet".into() } else { "A custom app".into() };
            }
        };
        match n {
            0 => format!("No {many} yet"),
            1 => format!("1 {one}"),
            _ => format!("{n} {many}"),
        }
    }
}

/// Who sees a space, from fewest to most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    /// Only whoever added it.
    Private,
    /// Only these members of the board. Whoever chooses them is always
    /// among them.
    Members(Vec<Uuid>),
    /// Everyone on the board.
    Board,
    /// Anyone with the link, signed in or not (`SpaceKind::can_be_public`).
    Public,
}

impl Visibility {
    /// The most members a list may name.
    pub const MAX_MEMBERS: usize = 1000;

    /// What the menus call it.
    pub fn label(&self) -> &'static str {
        match self {
            Visibility::Private => "Private",
            Visibility::Members(_) => "Chosen members",
            Visibility::Board => "Whole board",
            Visibility::Public => "Public",
        }
    }

    /// Its name in MCP's answers: `private`, `members`, `board` or
    /// `public`.
    pub fn slug(&self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Members(_) => "members",
            Visibility::Board => "board",
            Visibility::Public => "public",
        }
    }

    /// The same level, ignoring who's on a list.
    pub fn same_level(&self, other: &Visibility) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// A space in the board's trash, with everything in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedSpace {
    pub id: Uuid,
    pub kind: SpaceKind,
    pub title: String,
    pub emoji: Option<String>,
    /// Only the one trashing it sees it (they're the only one who can).
    pub private: bool,
    /// Only its chosen members see it.
    #[serde(default)]
    pub members_only: bool,
    pub trashed_at: DateTime<Utc>,
    /// `None` if they've since deleted their account.
    pub trashed_by: Option<PublicUser>,
}

/// A public space, as anyone with the link reads it (`/w/<space>`): a
/// wiki, or a diagram, slides or study space. (Named for wikis, which came
/// first; the wire name stays.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PublicWiki {
    pub space: Space,
    pub board_name: String,
    /// Its pages, but those in the trash; `parent_id` makes the tree. A
    /// study space's notes; none for diagrams and slides.
    pub pages: Vec<super::page::PageSummary>,
    /// What else is in it, but what's in the trash: a diagram space's
    /// diagrams, a slides space's presentations, a study space's decks; in
    /// the space's order.
    #[serde(default)]
    pub items: Vec<super::item::LinkTarget>,
}

/// The emoji the picker offers first; any other can be typed or pasted.
pub const EMOJI_CHOICES: &[&str] = &[
    "📄", "📝", "📚", "📖", "📓", "🗂️", "📌", "📎", "✅", "☑️", "🎯", "🚀", "🧭", "🗺️", "🏁", "⏱️",
    "🧠", "🎓", "🔬", "🧪", "🧮", "📐", "💡", "🔍", "🎮", "🎨", "🎵", "🎬", "📷", "💻", "🛠️", "⚙️",
    "🌱", "🌍", "🔥", "⭐", "❤️", "💬", "📣", "🏠", "💰", "📈", "🗓️", "🧩", "🐛", "🔒", "🌊", "☕",
];

/// The emoji, trimmed, or why it won't do. Only a rough check (emoji
/// sequences can be several characters long): something short, with no
/// spaces or letters in it.
pub fn clean_emoji(emoji: &str) -> Result<String, String> {
    let emoji = emoji.trim();
    let chars = emoji.chars().count();
    let plain = |c: char| c.is_whitespace() || c.is_control() || c.is_alphabetic();
    // Keycaps (1️⃣, #️⃣) start with a plain digit or symbol.
    let symbolic = emoji.chars().any(|c| c as u32 >= 0xA9);
    if chars == 0 || chars > 16 || emoji.chars().any(plain) || !symbolic {
        return Err("pick a single emoji".into());
    }
    Ok(emoji.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn slugs_round_trip_and_are_the_wire_names() {
        round_trips::<SpaceKind>();
        serde_is_slug::<SpaceKind>();
        serializes_as(SpaceKind::Todo, "\"todo\"");
    }

    #[test]
    fn default_titles_skip_ones_in_use() {
        let named = |title: &str| Space {
            id: Uuid::nil(),
            board_id: Uuid::nil(),
            kind: SpaceKind::Wiki,
            title: title.into(),
            emoji: None,
            is_public: false,
            private: false,
            members: None,
            created_by: None,
            count: 0,
        };
        assert_eq!(SpaceKind::Wiki.default_title(&[]), "Wiki");
        assert_eq!(SpaceKind::Todo.default_title(&[named("Wiki")]), "Todo board");
        assert_eq!(SpaceKind::Wiki.default_title(&[named("wiki"), named("Wiki 2")]), "Wiki 3");
    }

    #[test]
    fn titles_need_something_and_must_fit() {
        assert!(Space::validate_title("Handbook").is_ok());
        assert!(Space::validate_title("").is_err());
        assert!(Space::validate_title(&"x".repeat(Space::MAX_TITLE + 1)).is_err());
    }

    #[test]
    fn emoji_are_short_symbols() {
        assert_eq!(clean_emoji(" 📚 ").unwrap(), "📚");
        assert!(clean_emoji("🗂️").is_ok());
        assert!(clean_emoji("👩‍💻").is_ok());
        assert!(clean_emoji("1️⃣").is_ok());
        assert!(clean_emoji("").is_err());
        assert!(clean_emoji("a").is_err());
        assert!(clean_emoji("hi 📚").is_err());
        assert!(clean_emoji("1").is_err());
        assert!(clean_emoji(&"📚".repeat(17)).is_err());
        for emoji in EMOJI_CHOICES {
            assert!(clean_emoji(emoji).is_ok(), "{emoji}");
        }
    }

    #[test]
    fn summaries_count_what_is_inside() {
        let space = |kind, count| Space {
            id: Uuid::nil(),
            board_id: Uuid::nil(),
            kind,
            title: "x".into(),
            emoji: None,
            is_public: false,
            private: false,
            members: None,
            created_by: None,
            count,
        };
        assert_eq!(space(SpaceKind::Pages, 0).summary(), "No pages yet");
        assert_eq!(space(SpaceKind::Todo, 1).summary(), "1 open work item");
        assert_eq!(space(SpaceKind::Study, 3).summary(), "3 decks");
        assert_eq!(space(SpaceKind::Diagram, 1).summary(), "1 diagram");
        assert_eq!(space(SpaceKind::App, 0).summary(), "Not written yet");
    }
}
