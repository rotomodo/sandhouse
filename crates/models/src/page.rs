//! A space's pages: Markdown notes that nest. Pages spaces are made of
//! them, wikis too, and study spaces keep their notes in them. Members who
//! can edit add, edit and duplicate them, and editors trash them; the last
//! save wins, and every stretch of editing is kept as a revision.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{space::Visibility, user::PublicUser};

/// A page as the board's page tree shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    /// The page it sits under, in the same space; `None` at the top.
    pub parent_id: Option<Uuid>,
    pub title: String,
    /// Shown in place of the page icon (`Page::emoji`).
    #[serde(default)]
    pub emoji: Option<String>,
    /// New pages can be made from it (`Page::is_template`).
    #[serde(default)]
    pub is_template: bool,
    /// Its own limit on who sees it, if it has one (`Page::limit`).
    #[serde(default)]
    pub limit: Option<PageLimit>,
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
    pub space_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub title: String,
    /// Its icon, before the title and wherever it's listed, in place of the
    /// page icon; checked as a space's is (`space::clean_emoji`). Not part
    /// of its text: setting it moves neither `version` nor `updated_at`.
    #[serde(default)]
    pub emoji: Option<String>,
    /// A template: new pages can be made from it, copies of it and the
    /// pages under it with its placeholders filled in (`TemplateFill`),
    /// and `/template` puts its text in a page. Like the icon, not part of
    /// its text.
    #[serde(default)]
    pub is_template: bool,
    /// Its own limit on who sees it, narrower than its space and the pages
    /// above it; `None` for none: it's seen as the page above it is (see
    /// `PageLimit`). Pages under it are limited by it too.
    #[serde(default)]
    pub limit: Option<PageLimit>,
    /// Markdown.
    pub body: String,
    /// `None` if they've since deleted their account.
    pub created_by: Option<PublicUser>,
    pub updated_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// When it went in the trash, if it's there (see `TrashedPage`).
    pub trashed_at: Option<DateTime<Utc>>,
    /// Goes up by one whenever the title or body changes, however they
    /// changed; saves say which one they started from (see `Saved`).
    /// Defaults for servers from before there were versions.
    #[serde(default)]
    pub version: i32,
}

/// A page's own limit on who sees it, which the pages under it share:
/// always fewer than see what's above it (its space, and the pages it's
/// in). In a public wiki, `Board` keeps it off the public site; `Members`
/// is chosen people; `Private` only whoever limited it. Who may see a
/// page is everyone who sees its space and passes every limit above it
/// (the database's `page_visible`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "page_limit", rename_all = "lowercase"))]
pub enum PageLimit {
    Private,
    Members,
    Board,
}

impl PageLimit {
    /// The level it stands for (with nobody chosen, for `Members`).
    pub fn level(self) -> Visibility {
        match self {
            PageLimit::Private => Visibility::Private,
            PageLimit::Members => Visibility::Members(Vec::new()),
            PageLimit::Board => Visibility::Board,
        }
    }

    /// What the page's badge and menus call it.
    pub fn label(self) -> &'static str {
        match self {
            PageLimit::Private => "Only you",
            PageLimit::Members => "Chosen people",
            PageLimit::Board => "Board members only",
        }
    }
}

/// Who sees a page, for its visibility settings: its own limit, and who
/// sees what's above it, which a limit can only narrow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageVisibility {
    /// Its own limit (`Members` with its list); `None` for none.
    pub own: Option<Visibility>,
    /// Who sees what's above it: its space, narrowed by every limit on the
    /// pages it's in (`narrowed`).
    pub above: Visibility,
    /// Who added it, if they still have an account: only they may limit
    /// it to themselves.
    pub created_by: Option<Uuid>,
}

impl PageVisibility {
    /// The limits the page may have, fewest who see it first: the levels
    /// below `above` (`limits_below`).
    pub fn choices(&self) -> Vec<Visibility> {
        limits_below(&self.above)
    }
}

/// The limits a page may have under something seen by `above`: every level
/// below it. Under a public wiki, the board's members (off the public
/// site), chosen people or only you; under the board, chosen people or only
/// you; under chosen people, fewer of them or only you; under only one
/// person, nothing.
pub fn limits_below(above: &Visibility) -> Vec<Visibility> {
    match above {
        Visibility::Public => vec![Visibility::Private, Visibility::Members(Vec::new()), Visibility::Board],
        Visibility::Board | Visibility::Members(_) => vec![Visibility::Private, Visibility::Members(Vec::new())],
        Visibility::Private => Vec::new(),
    }
}

/// Who sees something seen by `outer`, limited by `limit` too: the fewer
/// of the two. Chosen people within chosen people are those on both lists.
pub fn narrowed(outer: &Visibility, limit: &Visibility) -> Visibility {
    match (outer, limit) {
        (Visibility::Private, _) | (_, Visibility::Private) => Visibility::Private,
        (Visibility::Members(ours), Visibility::Members(theirs)) => {
            let mut both: Vec<Uuid> = ours.iter().copied().filter(|member| theirs.contains(member)).collect();
            both.sort_unstable();
            both.dedup();
            Visibility::Members(both)
        }
        (Visibility::Members(list), _) | (_, Visibility::Members(list)) => Visibility::Members(list.clone()),
        (Visibility::Board, _) | (_, Visibility::Board) => Visibility::Board,
        (Visibility::Public, Visibility::Public) => Visibility::Public,
    }
}

/// What came of saving a page over the version it started from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Saved {
    /// It's saved: the page as it is now.
    Saved { page: Page },
    /// Someone saved first: here's theirs, to merge with and try again.
    Behind { latest: Page },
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
    pub space_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub emoji: Option<String>,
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

/// What a template's placeholders become in a page made from it: `{{date}}`
/// (`2026-11-01`), `{{time}}` (`14:05`), both the maker's own where the app
/// knows it (the server's, in UTC, otherwise), and `{{me}}` (their name).
/// Anything else in braces is left as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemplateFill {
    pub date: String,
    pub time: String,
    pub me: String,
}

impl TemplateFill {
    /// For `at`, local or not, by `me`.
    pub fn at(at: chrono::NaiveDateTime, me: &str) -> Self {
        TemplateFill { date: at.format("%Y-%m-%d").to_string(), time: at.format("%H:%M").to_string(), me: me.to_owned() }
    }

    /// `text` with its placeholders filled in (spaces inside the braces
    /// allowed, any case: `{{ Date }}`).
    pub fn fill(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find("{{") {
            out.push_str(&rest[..open]);
            let after = &rest[open + 2..];
            let value = after.find("}}").and_then(|close| {
                let name = after[..close].trim().to_ascii_lowercase();
                let value = match name.as_str() {
                    "date" => &self.date,
                    "time" => &self.time,
                    "me" => &self.me,
                    _ => return None,
                };
                Some((value, close))
            });
            match value {
                Some((value, close)) => {
                    out.push_str(value);
                    rest = &after[close + 2..];
                }
                None => {
                    out.push_str("{{");
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// A title made from a template's, filled in and cut to fit.
    pub fn title(&self, title: &str) -> String {
        self.fill(title).trim().chars().take(Page::MAX_TITLE).collect::<String>().trim_end().to_owned()
    }
}

pub fn display_title(title: &str) -> &str {
    if title.is_empty() { "Untitled" } else { title }
}

/// One stretch of someone's editing, as the page's history lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    pub id: Uuid,
    pub title: String,
    /// `None` if they've since deleted their account.
    pub edited_by: Option<PublicUser>,
    pub created_at: DateTime<Utc>,
    /// Its last save.
    pub updated_at: DateTime<Utc>,
}

impl Revision {
    pub fn display_title(&self) -> &str {
        display_title(&self.title)
    }
}

/// A page's history: newest first, the first being the page as it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageHistory {
    pub page: Page,
    pub revisions: Vec<Revision>,
}

/// One revision in full, with what it changed from the one before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RevisionView {
    pub revision: Revision,
    pub body: String,
    /// The title before, if this revision changed it.
    pub old_title: Option<String>,
    /// The body, line by line, against the revision before (all added for
    /// the first).
    pub diff: Vec<DiffLine>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffKind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

/// The lines of `new` against `old`: kept, added and removed, in reading
/// order (removed before added where a line changed). A longest common
/// subsequence once the shared start and end are set aside; past a few
/// thousand changed lines each way, that gets slow, so it just says
/// everything between changed.
pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    const MAX_CELLS: usize = 4_000_000;
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let line = |kind, text: &str| DiffLine { kind, text: text.to_owned() };

    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);

    let mut out: Vec<DiffLine> = old[..start].iter().map(|text| line(DiffKind::Same, text)).collect();
    if a.len() * b.len() > MAX_CELLS {
        out.extend(a.iter().map(|text| line(DiffKind::Removed, text)));
        out.extend(b.iter().map(|text| line(DiffKind::Added, text)));
    } else {
        // lcs[i][j]: the longest common run of a[i..] and b[j..].
        let mut lcs = vec![vec![0u32; b.len() + 1]; a.len() + 1];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                out.push(line(DiffKind::Same, a[i]));
                i += 1;
                j += 1;
            } else if j == b.len() || (i < a.len() && lcs[i + 1][j] >= lcs[i][j + 1]) {
                out.push(line(DiffKind::Removed, a[i]));
                i += 1;
            } else {
                out.push(line(DiffKind::Added, b[j]));
                j += 1;
            }
        }
    }
    out.extend(old[old.len() - end..].iter().map(|text| line(DiffKind::Same, text)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill() -> TemplateFill {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap().and_hms_opt(9, 5, 0).unwrap();
        TemplateFill::at(at, "ada")
    }

    #[test]
    fn templates_placeholders_fill_in() {
        let fill = fill();
        assert_eq!(fill.fill("Notes {{date}} at {{time}} by {{me}}"), "Notes 2026-11-01 at 09:05 by ada");
        assert_eq!(fill.fill("{{ Date }}/{{ME}}"), "2026-11-01/ada");
        // Anything else in braces stays as written.
        assert_eq!(fill.fill("{{name}} {{date"), "{{name}} {{date");
        assert_eq!(fill.fill("{{{{date}}}}"), "{{2026-11-01}}");
        assert_eq!(fill.fill("no placeholders, ünïcode"), "no placeholders, ünïcode");
    }

    #[test]
    fn template_titles_fit() {
        let fill = fill();
        assert_eq!(fill.title("  Standup {{date}} "), "Standup 2026-11-01");
        let long = "x".repeat(Page::MAX_TITLE) + "{{date}}";
        assert_eq!(fill.title(&long).chars().count(), Page::MAX_TITLE);
    }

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

    fn kinds(diff: &[DiffLine]) -> Vec<(DiffKind, &str)> {
        diff.iter().map(|line| (line.kind, line.text.as_str())).collect()
    }

    #[test]
    fn diffs_show_what_changed_line_by_line() {
        use DiffKind::*;
        let diff = line_diff("a\nb\nc\nd", "a\nB\nc\nd\ne");
        assert_eq!(kinds(&diff), [(Same, "a"), (Removed, "b"), (Added, "B"), (Same, "c"), (Same, "d"), (Added, "e")]);
        assert_eq!(kinds(&line_diff("", "x")), [(Added, "x")]);
        assert_eq!(kinds(&line_diff("x\ny", "")), [(Removed, "x"), (Removed, "y")]);
        assert_eq!(kinds(&line_diff("same", "same")), [(Same, "same")]);
        // A line moved: one side or the other, but every line accounted for.
        let moved = line_diff("1\n2\n3", "2\n3\n1");
        assert_eq!(moved.iter().filter(|l| l.kind == Same).count(), 2);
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

    #[test]
    fn page_limits_are_the_levels_below_whats_above() {
        let (ada, bo, cy) = (Uuid::from_u128(10), Uuid::from_u128(11), Uuid::from_u128(12));
        assert_eq!(limits_below(&Visibility::Public).len(), 3);
        assert!(!limits_below(&Visibility::Board).contains(&Visibility::Board));
        assert_eq!(limits_below(&Visibility::Members(vec![ada])).len(), 2);
        // Nothing below only one person.
        assert!(limits_below(&Visibility::Private).is_empty());
        assert_eq!(narrowed(&Visibility::Public, &Visibility::Board), Visibility::Board);
        assert_eq!(narrowed(&Visibility::Board, &Visibility::Members(vec![bo, ada])), Visibility::Members(vec![bo, ada]));
        assert_eq!(
            narrowed(&Visibility::Members(vec![ada, bo]), &Visibility::Members(vec![cy, bo])),
            Visibility::Members(vec![bo])
        );
        assert_eq!(narrowed(&Visibility::Members(vec![ada]), &Visibility::Private), Visibility::Private);
        assert_eq!(narrowed(&Visibility::Private, &Visibility::Board), Visibility::Private);
    }
}
