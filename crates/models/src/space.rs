//! Project spaces: what a board holds besides its channels. A board starts
//! with none; members add them from the overview (or the side panel), each
//! one of a few kinds, with a title and, if they like, an emoji in place of
//! the kind's icon. A board can have several of a kind.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{slug::slug_enum, user::PublicUser};
use crate::text::{Invalid, at_most, required};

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
        /// Freehand sketches on lined, squared or dotted paper, with a pen
        /// and a highlighter.
        Draw = "draw" {
            label: "Draw",
            description: "Sketches and handwritten notes.",
        },
        /// Slide decks, laid out in Markdown, presented with the board
        /// following along.
        Slides = "slides" {
            label: "Slides",
            description: "Presentations and slide decks.",
        },
        /// Papers in LaTeX, written together and compiled to a PDF beside
        /// them, with a shared library of references.
        Latex = "latex" {
            label: "LaTeX",
            description: "Research papers in LaTeX, written together, with the PDF beside them.",
        },
        /// A custom app. Not offered (`offered`): the feature lives on the
        /// `feat/custom-apps` branch until it's tested. Kept so boards that
        /// already have one still load; its tables stay too.
        App = "app" {
            label: "Custom app",
            description: "A small app of your own, written in HTML.",
        },
    }
}

/// How many kinds the new space menu shows before "More".
pub const MENU_KINDS: usize = 4;

/// How much use a board needs of its own before that counts as much as
/// what boards like it use: its own share of the order is `n / (n +
/// OWN_PRIOR)`, `n` its spaces plus the days it's been worked in (recent
/// ones counting more). So a new board goes by boards like it, and after a
/// few spaces or days of work by itself, mostly.
pub const OWN_PRIOR: f32 = 2.0;

/// The kinds, most likely wanted first, for the new space menu
/// (`backend::space_order`): a board's own use of each (`own`: spaces plus
/// active days, any scale) mixed with what boards like it use (`others`:
/// shares adding up to about 1). Kinds with nothing to go on keep `ALL`'s
/// order, after the rest.
pub fn order_kinds(own: &[(SpaceKind, f32)], others: &[(SpaceKind, f32)]) -> Vec<SpaceKind> {
    let total: f32 = own.iter().map(|(_, used)| used.max(0.0)).sum();
    let mine = total / (total + OWN_PRIOR);
    let of = |list: &[(SpaceKind, f32)], kind: SpaceKind| -> f32 {
        list.iter().filter(|(k, _)| *k == kind).map(|(_, value)| value.max(0.0)).sum()
    };
    let score = |kind: SpaceKind| -> f32 {
        let own = if total > 0.0 { of(own, kind) / total } else { 0.0 };
        mine * own + (1.0 - mine) * of(others, kind)
    };
    let mut kinds: Vec<(SpaceKind, f32)> = SpaceKind::ALL.iter().map(|&kind| (kind, score(kind))).collect();
    // Stable, so ties keep `ALL`'s order.
    kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
    kinds.into_iter().map(|(kind, _)| kind).collect()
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
            SpaceKind::Draw => "Lecture notes",
            SpaceKind::Slides => "Pitch deck",
            SpaceKind::App => "Scoreboard",
            SpaceKind::Latex => "Thesis",
        }
    }

    // What differs by kind. Each is a `match` with no `_` arm, so a new kind
    // doesn't build until it's answered every one of these (and the other
    // matches on `SpaceKind`: its view in `ui/pages/board/space.rs`, its
    // icon in `icon::space_kind`, `Space::summary`).

    /// Whether the side panel shows its pages as a tree under it, with a +
    /// for a new one. Not study spaces: their notes live on the space's
    /// own page.
    pub fn has_page_tree(self) -> bool {
        match self {
            SpaceKind::Pages | SpaceKind::Wiki => true,
            SpaceKind::Todo
            | SpaceKind::Study
            | SpaceKind::Diagram
            | SpaceKind::Draw
            | SpaceKind::Slides
            | SpaceKind::App
            | SpaceKind::Latex => false,
        }
    }

    /// Whether that tree starts open. Wikis start closed (they have their
    /// own contents); either opens when one of its pages is open.
    pub fn starts_expanded(self) -> bool {
        match self {
            SpaceKind::Pages => true,
            SpaceKind::Wiki
            | SpaceKind::Todo
            | SpaceKind::Study
            | SpaceKind::Diagram
            | SpaceKind::Draw
            | SpaceKind::Slides
            | SpaceKind::App
            | SpaceKind::Latex => false,
        }
    }

    /// Whether a new space can be of this kind: in the new space menu, and
    /// accepted by `actions::spaces::create`.
    pub fn offered(self) -> bool {
        match self {
            SpaceKind::Pages
            | SpaceKind::Todo
            | SpaceKind::Wiki
            | SpaceKind::Study
            | SpaceKind::Diagram
            | SpaceKind::Draw
            | SpaceKind::Slides
            | SpaceKind::Latex => true,
            SpaceKind::App => false,
        }
    }

    /// Every kind a new space can be, in `ALL`'s order.
    pub fn all_offered() -> Vec<SpaceKind> {
        SpaceKind::ALL.into_iter().filter(|kind| kind.offered()).collect()
    }

    /// Whether it can be made public, for anyone with the link: its pages
    /// (`/w/<space>`), diagrams, presentations or decks. Not todo boards
    /// (who's doing what is the board's business), plain pages or apps.
    /// (The database checks the same kinds: `spaces_public_kinds`.)
    pub fn can_be_public(self) -> bool {
        match self {
            SpaceKind::Wiki | SpaceKind::Diagram | SpaceKind::Slides | SpaceKind::Study => true,
            SpaceKind::Pages | SpaceKind::Todo | SpaceKind::Draw | SpaceKind::App | SpaceKind::Latex => false,
        }
    }

    /// Whether its pages read like a docs site: they open in the reader and
    /// their `[[links]]` resolve to each other.
    pub fn reads_as_wiki(self) -> bool {
        match self {
            SpaceKind::Wiki => true,
            SpaceKind::Pages
            | SpaceKind::Todo
            | SpaceKind::Study
            | SpaceKind::Diagram
            | SpaceKind::Draw
            | SpaceKind::Slides
            | SpaceKind::App
            | SpaceKind::Latex => false,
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
    /// A wiki's home page, where it opens (`wiki::home`), if one's been
    /// set and it's out of the trash; always `None` for other kinds.
    #[serde(default)]
    pub home_page: Option<Uuid>,
    /// What's in it, for the overview: pages (pages and wikis), open work
    /// items (todo boards), decks (study), diagrams, presentations, or for an app, 1 once
    /// it's been written (unused while apps aren't offered).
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
    pub fn validate_title(title: &str) -> Result<(), Invalid> {
        check_title(title, Self::MAX_TITLE)
    }

    /// What the overview says is in it.
    pub fn summary(&self) -> String {
        let n = self.count;
        let (one, many) = match self.kind {
            SpaceKind::Pages | SpaceKind::Wiki => ("page", "pages"),
            SpaceKind::Todo => ("open work item", "open work items"),
            SpaceKind::Study => ("deck", "decks"),
            SpaceKind::Diagram => ("diagram", "diagrams"),
            SpaceKind::Draw => ("sketch", "sketches"),
            SpaceKind::Slides => ("presentation", "presentations"),
            SpaceKind::Latex => ("document", "documents"),
            SpaceKind::App => return "Not available".into(),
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

/// The emoji the picker suggests for icons, on its first tab; any other
/// can be searched for or pasted.
pub const EMOJI_CHOICES: &[&str] = &[
    "📄", "📝", "📚", "📖", "📓", "🗂️", "📌", "📎", "✅", "☑️", "🎯", "🚀", "🧭", "🗺️", "🏁", "⏱️", "🧠", "🎓", "🔬",
    "🧪", "🧮", "📐", "💡", "🔍", "🎮", "🎨", "🎵", "🎬", "📷", "💻", "🛠️", "⚙️", "🌱", "🌍", "🔥", "⭐", "❤️", "💬",
    "📣", "🏠", "💰", "📈", "🗓️", "🧩", "🐛", "🔒", "🌊", "☕",
];

/// The emoji, trimmed, or why it won't do. Only a rough check (emoji
/// sequences can be several characters long): something short, with no
/// spaces or letters in it, but for letters drawn as emoji (🅰️, ℹ️, Ⓜ️:
/// a letter with U+FE0F, emoji presentation, right after it).
pub fn clean_emoji(emoji: &str) -> Result<String, Invalid> {
    const EMOJI_STYLE: char = '\u{FE0F}';
    let emoji = emoji.trim();
    let chars: Vec<char> = emoji.chars().collect();
    let plain = |(i, c): (usize, &char)| {
        c.is_whitespace() || c.is_control() || (c.is_alphabetic() && chars.get(i + 1) != Some(&EMOJI_STYLE))
    };
    // Keycaps (1️⃣, #️⃣) start with a plain digit or symbol.
    let symbolic = chars.iter().any(|&c| c as u32 >= 0xA9);
    if chars.is_empty() || chars.len() > 16 || chars.iter().enumerate().any(plain) || !symbolic {
        return Err("pick a single emoji".into());
    }
    Ok(emoji.to_owned())
}

/// Checks a trimmed title of a space or something in one (a diagram, a
/// presentation, a LaTeX document): not empty, at most `max` characters.
/// Each kind's `validate_title` is this with its own limit.
pub fn check_title(title: &str, max: usize) -> Result<(), Invalid> {
    required(title, "give it a title")?;
    at_most(title, max, "titles are")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slug::testing::*;

    #[test]
    fn with_nothing_to_go_on_the_menu_keeps_its_usual_order() {
        assert_eq!(order_kinds(&[], &[]), SpaceKind::ALL);
    }

    #[test]
    fn a_new_board_goes_by_boards_like_it() {
        let others = [(SpaceKind::Study, 0.6), (SpaceKind::Slides, 0.3), (SpaceKind::Pages, 0.1)];
        let order = order_kinds(&[], &others);
        assert_eq!(order[..3], [SpaceKind::Study, SpaceKind::Slides, SpaceKind::Pages]);
        // The rest keep their usual order.
        let rest: Vec<SpaceKind> = SpaceKind::ALL.iter().copied().filter(|kind| !order[..3].contains(kind)).collect();
        assert_eq!(order[3..], rest[..]);
    }

    #[test]
    fn a_boards_own_use_soon_outweighs_its_neighbours() {
        let others = [(SpaceKind::Study, 0.9), (SpaceKind::Todo, 0.1)];
        // One diagram space: half its own, so not yet ahead of Study.
        assert_eq!(order_kinds(&[(SpaceKind::Diagram, 1.0)], &others)[0], SpaceKind::Study);
        // A few days' work in it, and it leads.
        let order = order_kinds(&[(SpaceKind::Diagram, 6.0)], &others);
        assert_eq!(order[..3], [SpaceKind::Diagram, SpaceKind::Study, SpaceKind::Todo]);
        // Making a space of a kind moves it up.
        let before = order_kinds(&[(SpaceKind::Diagram, 6.0)], &others);
        let after = order_kinds(&[(SpaceKind::Diagram, 6.0), (SpaceKind::Latex, 1.0)], &others);
        let at = |order: &[SpaceKind]| order.iter().position(|&kind| kind == SpaceKind::Latex).unwrap();
        assert!(at(&after) < at(&before));
    }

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
            home_page: None,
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
        assert!(clean_emoji("🅰️").is_ok() && clean_emoji("ℹ️").is_ok() && clean_emoji("Ⓜ️").is_ok());
        assert!(clean_emoji("🅰").is_err());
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
            home_page: None,
            count,
        };
        assert_eq!(space(SpaceKind::Pages, 0).summary(), "No pages yet");
        assert_eq!(space(SpaceKind::Todo, 1).summary(), "1 open work item");
        assert_eq!(space(SpaceKind::Study, 3).summary(), "3 decks");
        assert_eq!(space(SpaceKind::Diagram, 1).summary(), "1 diagram");
        assert_eq!(space(SpaceKind::App, 0).summary(), "Not available");
    }
}
