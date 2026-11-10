//! A space's pages: Markdown notes that nest. Pages spaces are made of
//! them, wikis too, and study spaces keep their notes in them. Members who
//! can edit add, edit and duplicate them, and editors trash them. Each is
//! a space document (`PAGE`), edited together, and every stretch of
//! someone's editing is kept as a revision.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::user::PublicUser;

/// A page as the board's page tree shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSummary {
    pub id: Uuid,
    pub space_id: Uuid,
    /// The page or folder it sits under, in the same space; `None` at the
    /// top.
    pub parent_id: Option<Uuid>,
    pub title: String,
    /// Shown in place of the page icon (`Page::emoji`).
    #[serde(default)]
    pub emoji: Option<String>,
    /// New pages can be made from it (`Page::is_template`).
    #[serde(default)]
    pub is_template: bool,
    pub updated_at: DateTime<Utc>,
    /// A folder (`models::folder`), not a page: pages and folders sit in
    /// it. Only the side panel's list has them (`summaries`).
    #[serde(default)]
    pub folder: bool,
}

/// The pages and folders among a board's documents (`DocMeta`, as an app
/// keeps them) that aren't in the trash, in their order: the side panel's
/// trees.
pub fn summaries(metas: impl IntoIterator<Item = crate::sync::DocMeta>) -> Vec<PageSummary> {
    use crate::space_doc::Kind;
    let folder = crate::folder::FOLDER.name();
    let mut metas: Vec<_> = metas
        .into_iter()
        .filter(|meta| (meta.kind == PAGE.name() || meta.kind == folder) && meta.trashed_at.is_none())
        .collect();
    metas.sort_by_key(|meta| meta.position);
    metas
        .into_iter()
        .map(|meta| PageSummary {
            emoji: meta.summary["emoji"].as_str().map(str::to_owned),
            is_template: meta.summary["template"].as_bool() == Some(true),
            folder: meta.kind == folder,
            id: meta.id,
            space_id: meta.space,
            parent_id: meta.parent,
            title: meta.title,
            updated_at: meta.updated_at,
        })
        .collect()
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
    /// page icon; checked as a space's is (`space::clean_emoji`).
    #[serde(default)]
    pub emoji: Option<String>,
    /// A template: new pages can be made from it, copies of it and the
    /// pages under it with its placeholders filled in (`TemplateFill`),
    /// and `/template` puts its text in a page.
    #[serde(default)]
    pub is_template: bool,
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
        TemplateFill {
            date: at.format("%Y-%m-%d").to_string(),
            time: at.format("%H:%M").to_string(),
            me: me.to_owned(),
        }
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
}

/// A page as a space document (`PAGE`, `.smd`): its title and body are live
/// text, merged as people type; its icon and whether it's a template, plain
/// values. Where it sits (space, the page above, order) is its row's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageFile {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
    #[serde(default)]
    pub body: String,
}

static PAGE_SHAPE: crate::space_doc::Shape = crate::space_doc::Shape {
    fields: &[
        ("title", crate::space_doc::Field::Text { max: Page::MAX_TITLE }),
        ("body", crate::space_doc::Field::Text { max: Page::MAX_BODY }),
    ],
};

pub const PAGE_GUIDE: &str = "A page (`smd`) is Markdown under a short header: \
`---`, then `title: <title>` and, if wanted, `emoji: <one emoji>` and `template: true` \
(new pages can be made from it), then `---`, then the body. Link another page with \
`[[Its title]]` in a wiki, or `[text](item:page/<id>)` anywhere.";

/// Pages, as a kind of space document.
pub struct PageKind;

pub static PAGE: PageKind = PageKind;

impl crate::space_doc::Kind for PageKind {
    fn name(&self) -> &'static str {
        "page"
    }

    fn extension(&self) -> &'static str {
        "smd"
    }

    fn spaces(&self) -> &'static [crate::space::SpaceKind] {
        use crate::space::SpaceKind;
        &[SpaceKind::Pages, SpaceKind::Wiki, SpaceKind::Study]
    }

    fn shape(&self) -> &'static crate::space_doc::Shape {
        &PAGE_SHAPE
    }

    fn nests(&self) -> bool {
        true
    }

    fn guide(&self) -> &'static str {
        PAGE_GUIDE
    }

    fn parse(&self, value: serde_json::Value) -> Result<serde_json::Value, crate::space_doc::DocError> {
        let mut page: PageFile = serde_json::from_value(value).map_err(|e| crate::space_doc::err(e.to_string()))?;
        page.title = page.title.trim().to_owned();
        Page::validate(&page.title, &page.body).map_err(crate::space_doc::DocError)?;
        page.emoji = match page.emoji.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(emoji) => Some(crate::space::clean_emoji(emoji).map_err(crate::space_doc::DocError)?),
        };
        serde_json::to_value(&page).map_err(|e| crate::space_doc::err(e.to_string()))
    }

    /// Markdown under a header: `---`, `key: value` lines (values as JSON
    /// strings), `---`.
    fn render(&self, value: &serde_json::Value) -> String {
        let page: PageFile = serde_json::from_value(value.clone()).unwrap_or(PageFile {
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            emoji: None,
            template: false,
            body: value["body"].as_str().unwrap_or_default().to_owned(),
        });
        let quoted = |text: &str| serde_json::Value::String(text.to_owned()).to_string();
        let mut out = format!("---\ntitle: {}\n", quoted(&page.title));
        if let Some(emoji) = &page.emoji {
            out.push_str(&format!("emoji: {}\n", quoted(emoji)));
        }
        if page.template {
            out.push_str("template: true\n");
        }
        out.push_str("---\n");
        out.push_str(&page.body);
        out
    }

    /// `render`'s text back. Values may be bare (`title: Plan`) or quoted;
    /// with no header, it's all body and untitled.
    fn unrender(&self, text: &str) -> Result<serde_json::Value, crate::space_doc::DocError> {
        use crate::space_doc::err;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
            return Ok(serde_json::json!({ "title": "", "body": text }));
        };
        let mut object = serde_json::Map::new();
        let mut at = 0;
        let mut closed = false;
        for line in rest.split_inclusive('\n') {
            at += line.len();
            let line = line.trim_end_matches(['\n', '\r']);
            if line == "---" {
                closed = true;
                break;
            }
            if line.trim().is_empty() {
                continue;
            }
            let Some((key, raw)) = line.split_once(':') else {
                return Err(err(format!("the header's lines are `key: value`, not {line:?}")));
            };
            let raw = raw.trim();
            let value = match key.trim() {
                "template" => match raw {
                    "true" => serde_json::Value::Bool(true),
                    "false" => serde_json::Value::Bool(false),
                    _ => return Err(err("template is true or false")),
                },
                "title" | "emoji" => match serde_json::from_str::<String>(raw) {
                    Ok(text) => serde_json::Value::String(text),
                    Err(_) => serde_json::Value::String(raw.to_owned()),
                },
                other => return Err(err(format!("a page's header has title, emoji and template, not {other:?}"))),
            };
            object.insert(key.trim().to_owned(), value);
        }
        if !closed {
            return Err(err("the header ends with a line of `---`"));
        }
        object.entry("title").or_insert(serde_json::Value::String(String::new()));
        object.insert("body".into(), serde_json::Value::String(rest[at..].to_owned()));
        Ok(serde_json::Value::Object(object))
    }

    fn title(&self, value: &serde_json::Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }

    /// Its icon and whether it's a template, for the page tree.
    fn summary(&self, value: &serde_json::Value) -> serde_json::Value {
        let mut summary = serde_json::Map::new();
        if let Some(emoji) = value["emoji"].as_str() {
            summary.insert("emoji".into(), emoji.into());
        }
        if value["template"].as_bool() == Some(true) {
            summary.insert("template".into(), true.into());
        }
        serde_json::Value::Object(summary)
    }

    fn plain_text(&self, value: &serde_json::Value) -> String {
        [value["title"].as_str(), value["body"].as_str()]
            .into_iter()
            .flatten()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use crate::space_doc::Kind;

    #[test]
    fn a_page_file_reads_back_as_written() {
        let value =
            serde_json::json!({ "title": "Plan", "emoji": "🧪", "template": true, "body": "# Plan\n\n- one\n" });
        let value = PAGE.parse(value).unwrap();
        let text = PAGE.render(&value);
        assert!(text.starts_with("---\ntitle: \"Plan\"\nemoji: \"🧪\"\ntemplate: true\n---\n# Plan"), "{text}");
        assert_eq!(PAGE.parse(PAGE.unrender(&text).unwrap()).unwrap(), value);
        // Plain values, and the defaults left out.
        let bare = PAGE.unrender("---\ntitle: Notes: day one\n---\nbody").unwrap();
        assert_eq!(bare, serde_json::json!({ "title": "Notes: day one", "body": "body" }));
        assert_eq!(PAGE.render(&PAGE.parse(bare).unwrap()), "---\ntitle: \"Notes: day one\"\n---\nbody");
        // No header: all body.
        assert_eq!(PAGE.unrender("just text\n").unwrap()["body"], "just text\n");
    }

    #[test]
    fn a_page_file_keeps_to_the_rules() {
        assert!(PAGE.unrender("---\ntitle: x\n").is_err(), "unclosed header");
        assert!(PAGE.unrender("---\nauthor: me\n---\n").is_err(), "unknown key");
        let long = serde_json::json!({ "title": "x".repeat(Page::MAX_TITLE + 1), "body": "" });
        assert!(PAGE.parse(long).is_err());
        assert!(PAGE.parse(serde_json::json!({ "title": "x", "emoji": "not one" })).is_err());
        assert_eq!(PAGE.plain_text(&serde_json::json!({ "title": "T", "body": "B" })), "T\n\nB");
    }
}
