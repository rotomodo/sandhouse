//! A board's pages: Markdown notes that nest, like a small wiki. Any member
//! can add, edit, duplicate and trash them; the last save wins.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;

/// A page as the board's page tree shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSummary {
    pub id: Uuid,
    /// The page it sits under; `None` at the top.
    pub parent_id: Option<Uuid>,
    pub title: String,
    pub updated_at: DateTime<Utc>,
}

impl PageSummary {
    pub fn display_title(&self) -> &str {
        display_title(&self.title)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: Uuid,
    pub board_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub title: String,
    /// Markdown.
    pub body: String,
    /// `None` if they've since deleted their account.
    pub created_by: Option<PublicUser>,
    pub updated_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// When it went in the trash, if it's there (see `TrashedPage`).
    pub trashed_at: Option<DateTime<Utc>>,
}

impl Page {
    pub const MAX_TITLE: usize = 200;
    pub const MAX_BODY: usize = 100_000;

    pub fn display_title(&self) -> &str {
        display_title(&self.title)
    }

    /// Checks a trimmed title and a body. Pages may be untitled while
    /// they're being written. The browser and the server both run it.
    pub fn validate(title: &str, body: &str) -> Result<(), String> {
        if title.chars().count() > Self::MAX_TITLE {
            return Err(format!("titles are at most {} characters", Self::MAX_TITLE));
        }
        if body.chars().count() > Self::MAX_BODY {
            return Err(format!("pages are at most {} characters", Self::MAX_BODY));
        }
        Ok(())
    }

    /// A duplicate's title: the original's, marked as a copy, cut to fit.
    pub fn copy_title(title: &str) -> String {
        const MARK: &str = " (copy)";
        let keep = Self::MAX_TITLE - MARK.chars().count();
        let title: String = display_title(title).chars().take(keep).collect();
        format!("{}{MARK}", title.trim_end())
    }
}

/// A page in the trash, as the trash lists it: one moved there by hand, with
/// the pages under it that went along counted. They come back together, or
/// go for good together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedPage {
    pub id: Uuid,
    pub title: String,
    pub trashed_at: DateTime<Utc>,
    /// `None` if they've since deleted their account.
    pub trashed_by: Option<PublicUser>,
    /// How many pages under it went in with it.
    pub inside: i64,
}

impl TrashedPage {
    pub fn display_title(&self) -> &str {
        display_title(&self.title)
    }
}

fn display_title(title: &str) -> &str {
    if title.is_empty() { "Untitled" } else { title }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untitled_pages_say_so() {
        assert_eq!(display_title(""), "Untitled");
        assert_eq!(display_title("Level ideas"), "Level ideas");
    }

    #[test]
    fn titles_and_bodies_must_fit() {
        assert!(Page::validate("", "").is_ok());
        assert!(Page::validate(&"x".repeat(Page::MAX_TITLE + 1), "").is_err());
        assert!(Page::validate("Notes", &"x".repeat(Page::MAX_BODY + 1)).is_err());
    }

    #[test]
    fn copies_say_so_and_still_fit() {
        assert_eq!(Page::copy_title("Levels"), "Levels (copy)");
        assert_eq!(Page::copy_title(""), "Untitled (copy)");
        let long = Page::copy_title(&"x".repeat(Page::MAX_TITLE));
        assert_eq!(long.chars().count(), Page::MAX_TITLE);
        assert!(long.ends_with(" (copy)"));
        assert!(Page::validate(&long, "").is_ok());
    }
}
