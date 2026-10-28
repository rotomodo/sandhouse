//! Slide spaces' presentations: decks of slides, each a layout filled in
//! with Markdown, to make together and present. A presentation is saved
//! whole (`SlideDoc`, a JSON column) with a version that goes up on every
//! save, as diagrams are: a save says which version it started from, and if
//! someone saved in between it's refused with theirs, which the browser
//! merges with its own (`SlideDoc::merge`, slide by slide) and saves again.
//!
//! Presenting live (`LiveToServer`, `LiveToBrowser`) lets the board follow
//! along: whoever presents sends which slide they're on, and everyone
//! following sees it (`server::presenting`).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{merge, slug::slug_enum, user::PublicUser};

pub const MAX_TITLE: usize = 120;
pub const MAX_SLIDES: usize = 300;
/// A slide's title.
pub const MAX_SLIDE_TITLE: usize = 300;
/// Each of a slide's Markdown parts (`body`, `aside`), and its notes.
pub const MAX_TEXT: usize = 20_000;

slug_enum! {
    /// How a slide is laid out: which parts it has and where they go. `ALL`
    /// is in the order the new slide menu offers them; the slugs are their
    /// wire names.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum SlideLayout {
        /// A big title and a line under it: the first slide.
        Title = "title" {
            label: "Title",
            description: "A big title with a subtitle under it, to open with.",
        },
        /// A heading and Markdown under it: most slides.
        #[default]
        Content = "content" {
            label: "Title and content",
            description: "A heading, with text, a list, a picture or code under it.",
        },
        /// A heading over two columns side by side.
        Columns = "columns" {
            label: "Two columns",
            description: "A heading over two columns, to compare or pair things.",
        },
        /// A big title, alone, between parts of a talk.
        Section = "section" {
            label: "Section",
            description: "A big heading on its own, to start a new part.",
        },
        /// A picture (or anything) filling the slide, with a caption.
        Picture = "picture" {
            label: "Picture",
            description: "A picture filling the slide, with a caption under it.",
        },
    }
}

impl SlideLayout {
    /// What the slide's `body` is, in the editor ("Subtitle", "Left column"…).
    pub fn body_label(self) -> &'static str {
        match self {
            SlideLayout::Title | SlideLayout::Section => "Subtitle",
            SlideLayout::Content => "Content",
            SlideLayout::Columns => "Left column",
            SlideLayout::Picture => "Picture",
        }
    }

    /// What its `title` is: a caption, on a picture.
    pub fn title_label(self) -> &'static str {
        match self {
            SlideLayout::Picture => "Caption",
            SlideLayout::Title | SlideLayout::Content | SlideLayout::Columns | SlideLayout::Section => "Title",
        }
    }

    /// Whether it shows `aside` (the right column).
    pub fn has_aside(self) -> bool {
        match self {
            SlideLayout::Columns => true,
            SlideLayout::Title | SlideLayout::Content | SlideLayout::Section | SlideLayout::Picture => false,
        }
    }
}

slug_enum! {
    /// A presentation's colors and type, the same on every slide.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum SlideTheme {
        /// Dark text on white.
        #[default]
        Paper = "paper" { label: "Paper" },
        /// Light text on near black.
        Night = "night" { label: "Night" },
        /// Warm: brown on sand.
        Sand = "sand" { label: "Sand" },
        /// White on deep blue.
        Ocean = "ocean" { label: "Ocean" },
        /// Dark on mint green.
        Mint = "mint" { label: "Mint" },
    }
}

/// One slide. Which parts show depends on its layout; the others are kept,
/// so switching layouts back and forth loses nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub id: Uuid,
    #[serde(default)]
    pub layout: SlideLayout,
    /// Plain text.
    #[serde(default)]
    pub title: String,
    /// Markdown: the subtitle, the content, the left column or the picture.
    #[serde(default)]
    pub body: String,
    /// Markdown: the right column, on two columns.
    #[serde(default)]
    pub aside: String,
    /// The speaker's notes, Markdown, shown only in the presenter view.
    #[serde(default)]
    pub notes: String,
}

impl Slide {
    /// An empty slide, with an id of its own.
    pub fn new(layout: SlideLayout) -> Slide {
        Slide { id: Uuid::new_v4(), layout, title: String::new(), body: String::new(), aside: String::new(), notes: String::new() }
    }

    /// A copy, with an id of its own.
    pub fn copied(&self) -> Slide {
        Slide { id: Uuid::new_v4(), ..self.clone() }
    }

    /// What lists and the window title call it: its title, or failing that
    /// the first line of its text.
    pub fn name(&self) -> String {
        let first = |text: &str| text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
        let name = first(&self.title).or_else(|| first(&self.body)).unwrap_or_default();
        name.trim_start_matches(['#', '-', '*', '>', ' ']).chars().take(80).collect()
    }
}

/// A whole presentation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SlideDoc {
    #[serde(default)]
    pub theme: SlideTheme,
    #[serde(default)]
    pub slides: Vec<Slide>,
}

impl SlideDoc {
    /// What a new presentation starts with: a title slide to fill in.
    pub fn starter() -> SlideDoc {
        SlideDoc { theme: SlideTheme::default(), slides: vec![Slide::new(SlideLayout::Title)] }
    }

    pub fn slide(&self, id: Uuid) -> Option<&Slide> {
        self.slides.iter().find(|slide| slide.id == id)
    }

    pub fn slide_mut(&mut self, id: Uuid) -> Option<&mut Slide> {
        self.slides.iter_mut().find(|slide| slide.id == id)
    }

    pub fn index_of(&self, id: Uuid) -> Option<usize> {
        self.slides.iter().position(|slide| slide.id == id)
    }

    /// Moves slide `id` to just before `before`, or to the end if that's
    /// `None` (or not there).
    pub fn place(&mut self, id: Uuid, before: Option<Uuid>) {
        let Some(from) = self.index_of(id) else { return };
        let slide = self.slides.remove(from);
        let to = before.and_then(|before| self.index_of(before)).unwrap_or(self.slides.len());
        self.slides.insert(to, slide);
    }

    /// Checks sizes and counts, and that no two slides share an id. The
    /// browser runs it before saving and the server before writing.
    pub fn validate(&self) -> Result<(), String> {
        if self.slides.len() > MAX_SLIDES {
            return Err(format!("a presentation has at most {MAX_SLIDES} slides"));
        }
        let mut ids = HashSet::new();
        for (i, slide) in self.slides.iter().enumerate() {
            let n = i + 1;
            if !ids.insert(slide.id) {
                return Err(format!("slide {n} has the same id as another"));
            }
            if slide.title.chars().count() > MAX_SLIDE_TITLE {
                return Err(format!("slide {n}'s title is over {MAX_SLIDE_TITLE} characters"));
            }
            for (part, text) in [("text", &slide.body), ("right column", &slide.aside), ("notes", &slide.notes)] {
                if text.chars().count() > MAX_TEXT {
                    return Err(format!("slide {n}'s {part} is over {MAX_TEXT} characters"));
                }
            }
        }
        Ok(())
    }

    /// My changes and theirs, both made from `base`: slide by slide, what I
    /// added, changed or removed goes my way and the rest is theirs (see
    /// `merge::merge_list`), and the theme is mine if I changed it.
    pub fn merge(base: &SlideDoc, mine: &SlideDoc, theirs: &SlideDoc) -> SlideDoc {
        SlideDoc {
            theme: if mine.theme != base.theme { mine.theme } else { theirs.theme },
            slides: merge::merge_list(&base.slides, &mine.slides, &theirs.slides, |slide| slide.id),
        }
    }
}

/// A presentation, as its space lists it: with its first slide, for a
/// thumbnail.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresentationSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub theme: SlideTheme,
    pub first: Option<Slide>,
    pub slide_count: usize,
    pub updated_at: DateTime<Utc>,
    /// `None` if they've since deleted their account, or nobody's saved it.
    pub updated_by: Option<PublicUser>,
}

impl PresentationSummary {
    pub fn of(id: Uuid, space_id: Uuid, title: String, doc: SlideDoc, updated_at: DateTime<Utc>, updated_by: Option<PublicUser>) -> Self {
        let slide_count = doc.slides.len();
        let first = doc.slides.into_iter().next();
        PresentationSummary { id, space_id, title, theme: doc.theme, first, slide_count, updated_at, updated_by }
    }
}

/// A presentation, to edit or present.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Presentation {
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    pub doc: SlideDoc,
    pub version: i32,
    pub updated_at: DateTime<Utc>,
    pub updated_by: Option<PublicUser>,
    pub trashed_at: Option<DateTime<Utc>>,
}

/// What came of a save.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Saved {
    /// It's saved, as this version.
    Saved { version: i32 },
    /// Someone saved first: here's theirs, to merge with and try again.
    Behind { latest: Presentation },
}

/// A presentation in the board's trash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedPresentation {
    pub id: Uuid,
    pub space_id: Uuid,
    pub space_title: String,
    pub title: String,
    pub trashed_at: DateTime<Utc>,
    pub trashed_by: Option<PublicUser>,
}

/// A trimmed title, or why it won't do.
pub fn validate_title(title: &str) -> Result<(), String> {
    if title.is_empty() {
        return Err("give it a title".into());
    }
    if title.chars().count() > MAX_TITLE {
        return Err(format!("titles are at most {MAX_TITLE} characters"));
    }
    Ok(())
}

// --- Presenting live ----------------------------------------------------------

/// How often a live websocket is pinged, in seconds; it's closed after
/// `LIVE_TIMEOUT_SECS` without one.
pub const LIVE_PING_SECS: u32 = 15;
pub const LIVE_TIMEOUT_SECS: u64 = 45;

/// Someone presenting a presentation to the board right now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveSession {
    pub presentation: Uuid,
    pub presenter: PublicUser,
    /// The slide they're on.
    pub slide: Uuid,
    /// How many are following along.
    pub following: u32,
}

/// What a browser sends over a live websocket (`api::slides::present_live`
/// to present, `follow_live` to follow).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LiveToServer {
    /// The presenter moved to this slide. Ignored from followers.
    Go { slide: Uuid },
    Ping,
}

/// What the server sends over a live websocket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LiveToBrowser {
    /// You're presenting, or (following) who is and where they are.
    Live { presenter: PublicUser, slide: Uuid },
    /// The presenter moved on.
    Slide { slide: Uuid },
    /// To the presenter: how many are following now.
    Following { count: u32 },
    /// Someone else is presenting it already; yours didn't start.
    Taken { presenter: PublicUser },
    /// Following: nobody's presenting it.
    NotLive,
    /// The presenter stopped.
    Ended,
    /// You started presenting it somewhere else (another tab), which took
    /// over from here.
    Replaced,
    Pong,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::slug::testing::*;

    #[test]
    fn layouts_and_themes_round_trip() {
        round_trips::<SlideLayout>();
        round_trips::<SlideTheme>();
        assert_eq!(serde_json::to_string(&SlideLayout::Columns).unwrap(), "\"columns\"");
    }

    #[test]
    fn missing_parts_read_as_empty() {
        let doc: SlideDoc = serde_json::from_str(r#"{"slides": [{"id": "5eed0000-0000-4000-8000-000000000001"}]}"#).unwrap();
        assert_eq!(doc.theme, SlideTheme::Paper);
        assert_eq!(doc.slides[0].layout, SlideLayout::Content);
        assert_eq!(doc.slides[0].body, "");
    }

    #[test]
    fn validate_refuses_shared_ids_and_long_text() {
        let slide = Slide::new(SlideLayout::Content);
        let mut doc = SlideDoc { theme: SlideTheme::Night, slides: vec![slide.clone(), slide.copied()] };
        assert!(doc.validate().is_ok());
        doc.slides.push(slide);
        assert!(doc.validate().unwrap_err().contains("same id"));
        doc.slides.pop();
        doc.slides[1].notes = "x".repeat(MAX_TEXT + 1);
        assert!(doc.validate().unwrap_err().contains("notes"));
    }

    #[test]
    fn place_moves_a_slide() {
        let slides: Vec<Slide> = (0..3).map(|_| Slide::new(SlideLayout::Content)).collect();
        let ids: Vec<Uuid> = slides.iter().map(|slide| slide.id).collect();
        let mut doc = SlideDoc { theme: SlideTheme::Paper, slides };
        doc.place(ids[2], Some(ids[0]));
        assert_eq!(doc.slides.iter().map(|slide| slide.id).collect::<Vec<_>>(), [ids[2], ids[0], ids[1]]);
        doc.place(ids[2], None);
        assert_eq!(doc.slides.iter().map(|slide| slide.id).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn merge_keeps_both_peoples_slides_and_my_theme() {
        let base = SlideDoc { theme: SlideTheme::Paper, slides: vec![Slide::new(SlideLayout::Title), Slide::new(SlideLayout::Content)] };
        let mut mine = base.clone();
        mine.theme = SlideTheme::Ocean;
        mine.slides[0].title = "Mine".into();
        let mut theirs = base.clone();
        theirs.slides[1].body = "- theirs".into();
        theirs.slides.push(Slide::new(SlideLayout::Section));

        let merged = SlideDoc::merge(&base, &mine, &theirs);
        assert_eq!(merged.theme, SlideTheme::Ocean);
        assert_eq!(merged.slides.len(), 3);
        assert_eq!(merged.slides[0].title, "Mine");
        assert_eq!(merged.slides[1].body, "- theirs");

        // Their theme when I didn't touch it.
        let mut theirs = base.clone();
        theirs.theme = SlideTheme::Mint;
        assert_eq!(SlideDoc::merge(&base, &base, &theirs).theme, SlideTheme::Mint);
    }

    #[test]
    fn names_come_from_the_title_or_the_text() {
        let mut slide = Slide::new(SlideLayout::Content);
        slide.body = "\n## Why now\n- because".into();
        assert_eq!(slide.name(), "Why now");
        slide.title = "Roadmap".into();
        assert_eq!(slide.name(), "Roadmap");
    }
}
