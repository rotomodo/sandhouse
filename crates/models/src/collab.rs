//! Editing text together: a page's body, a LaTeX file, a work item's
//! description (which one: `DocOf`), each as a shared document (`PageDoc`),
//! on Loro, as space documents are (`space_doc`). Everyone's changes are
//! small edits ("insert `x` at this spot", "remove these characters") that
//! merge in any order to the same text, so nobody's typing is ever saved
//! over anyone else's.
//!
//! The same code runs in the browser, the apps and the server. The server
//! keeps each document's edits in order (`backend::db::docs`) and writes
//! the plain text back to where it lives (`board_pages.body`, ...) as they
//! come, for everything that reads it. Editors send edits (`api::docs`);
//! anything that writes a whole text instead (assistants, restoring a
//! revision, older apps) has the difference made into edits on the server
//! (`PageDoc::edit_to`), so it merges the same way.
//!
//! See `docs/guides/co-editing.md`.

use std::fmt;

use loro::{Container, ContainerTrait, ExportMode, LoroDoc, LoroText, ValueOrContainer, VersionVector};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

/// The shared text's name inside the document.
const BODY: &str = "body";

/// The largest edit (encoded) the server takes at once: a big paste, with
/// room to spare. A whole page's state is bigger than this, but only ever
/// goes the other way.
pub const MAX_UPDATE: usize = 1024 * 1024;

/// Something that isn't a document or an edit of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadUpdate(pub String);

impl fmt::Display for BadUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not an edit of this page: {}", self.0)
    }
}

fn bad(err: impl fmt::Display) -> BadUpdate {
    BadUpdate(err.to_string())
}

/// Where in its document a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAt {
    /// The document's one text (a work item's description, in `db::docs`).
    Own,
    /// A field of a space document (`space_doc`): a page's `body`.
    Field(&'static str),
    /// A text file of a LaTeX document (`latex::LATEX`), by its id.
    File(Uuid),
}

/// The text at `at` in a document, if it has one there.
fn find_text(doc: &LoroDoc, at: TextAt) -> Option<LoroText> {
    let text = |value: Option<ValueOrContainer>| match value {
        Some(ValueOrContainer::Container(Container::Text(text))) => Some(text),
        _ => None,
    };
    let root = doc.get_map(crate::space_doc::ROOT);
    match at {
        TextAt::Own => Some(doc.get_text(BODY)),
        TextAt::Field(key) => text(root.get(key)),
        TextAt::File(id) => {
            let Some(ValueOrContainer::Container(Container::MovableList(files))) = root.get("files") else {
                return None;
            };
            let id = id.to_string();
            (0..files.len()).find_map(|i| match files.get(i) {
                Some(ValueOrContainer::Container(Container::Map(file)))
                    if matches!(file.get("id"), Some(ValueOrContainer::Value(value)) if value.as_string().is_some_and(|s| **s == id)) =>
                {
                    text(file.get("body"))
                }
                _ => None,
            })
        }
    }
}

/// A text edited together, in its shared document (Loro): a document of
/// its own, or one text in a space document (`TextAt`).
pub struct PageDoc {
    doc: LoroDoc,
    body: LoroText,
}

impl PageDoc {
    /// An empty document, with an id of its own for the edits made on it.
    pub fn new() -> PageDoc {
        let doc = LoroDoc::new();
        let body = doc.get_text(BODY);
        PageDoc { doc, body }
    }

    /// A document holding `text`, as the server starts one for a page that
    /// hasn't had one. Only the server does: two made separately would
    /// each insert the text, and merged they'd say it twice.
    pub fn from_text(text: &str) -> PageDoc {
        let doc = PageDoc::new();
        if !text.is_empty() {
            doc.body.insert_utf8(0, text).expect("inserting at the start");
            doc.doc.commit();
        }
        doc
    }

    /// The document `state` (`state`, or edits) describes.
    pub fn from_state(state: &[u8]) -> Result<PageDoc, BadUpdate> {
        PageDoc::from_state_at(state, TextAt::Own)
    }

    /// The text at `at` in the document `state` describes.
    pub fn from_state_at(state: &[u8], at: TextAt) -> Result<PageDoc, BadUpdate> {
        let doc = crate::space_doc::new_doc();
        doc.import(state).map_err(bad)?;
        let body = find_text(&doc, at).ok_or_else(|| BadUpdate("there's no such text in it".into()))?;
        Ok(PageDoc { doc, body })
    }

    /// A copy, making edits as this one does (the same id): for one that
    /// replaces this one, never alongside it.
    pub fn copy(&self) -> PageDoc {
        let doc = self.doc.fork();
        doc.set_peer_id(self.doc.peer_id()).expect("a fork's id can be set");
        let body = doc.get_text(self.body.id());
        PageDoc { doc, body }
    }

    /// The text, as it reads now.
    pub fn text(&self) -> String {
        self.body.to_string()
    }

    /// Takes in an edit (or a whole state). Edits already in it change
    /// nothing, so the same one can come twice.
    pub fn apply(&mut self, update: &[u8]) -> Result<(), BadUpdate> {
        self.doc.import(update).map(|_| ()).map_err(bad)
    }

    /// Everything in it, as one update another document can take in.
    pub fn state(&self) -> Vec<u8> {
        self.doc.export(ExportMode::Snapshot).expect("a document exports")
    }

    /// How far along everyone's edits it is, in short, to compare and to
    /// ask for what's come since (`since`). Every edit moves it.
    pub fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }

    /// The edits it has beyond `version` (one of its own `version`s), as
    /// one update: everything since, whoever made it.
    pub fn since(&self, version: &[u8]) -> Vec<u8> {
        let from = VersionVector::decode(version).unwrap_or_default();
        self.doc.export(ExportMode::updates(&from)).expect("a document exports")
    }

    /// Whether some edit it took in is waiting on another it hasn't got.
    pub fn waiting(&self) -> bool {
        self.doc.export_pending_updates().ok().flatten().is_some()
    }

    /// Changes the text to `new` with as few edits as it takes, and returns
    /// them as one update; `None` if it's `new` already. Lines that are
    /// the same on both sides are kept, and within the lines that differ
    /// only the characters that do change. So when two people change the
    /// same line, each one's typing survives the other's.
    pub fn edit_to(&mut self, new: &str) -> Option<Vec<u8>> {
        let old = self.text();
        if old == new {
            return None;
        }
        let before = self.version();
        // From the end back, so the offsets before each still hold.
        for (old_range, new_range) in hunks(&old, new).into_iter().rev() {
            let (was, now) = (&old[old_range.clone()], &new[new_range]);
            let (start, end) = trim_common(was, now);
            let at = old_range.start + start;
            let removed = was.len() - end - start;
            if removed > 0 {
                self.body.delete_utf8(at, removed).expect("deleting what's there");
            }
            let added = &now[start..now.len() - end];
            if !added.is_empty() {
                self.body.insert_utf8(at, added).expect("inserting where there's text");
            }
        }
        self.doc.commit();
        Some(self.since(&before))
    }
}

impl Default for PageDoc {
    fn default() -> Self {
        PageDoc::new()
    }
}

/// Where `old` and `new` differ, as pairs of byte ranges: runs of lines
/// that don't match up (a longest common run of lines, as `merge_text`
/// finds them).
fn hunks(old: &str, new: &str) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let found = super::merge::matches(&a, &b);
    let offsets = |lines: &[&str]| -> Vec<usize> {
        let mut at = vec![0];
        for line in lines {
            at.push(at.last().copied().unwrap_or(0) + line.len());
        }
        at
    };
    let (in_a, in_b) = (offsets(&a), offsets(&b));
    let mut out = Vec::new();
    let (mut i0, mut j0) = (0, 0);
    let anchors =
        found.iter().enumerate().filter_map(|(i, j)| j.map(|j| (i, j))).chain(std::iter::once((a.len(), b.len())));
    for (i, j) in anchors {
        if i > i0 || j > j0 {
            out.push((in_a[i0]..in_a[i], in_b[j0]..in_b[j]));
        }
        (i0, j0) = (i + 1, j + 1);
    }
    out
}

/// How many bytes `a` and `b` share at the start and, after that, at the
/// end, at character boundaries.
fn trim_common(a: &str, b: &str) -> (usize, usize) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let end: usize = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    (start, end)
}

/// Bytes on the wire, as base64 text (half the size of a JSON list of
/// numbers).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    /// As base64 text: how they go on the wire, and how the page editor
    /// keeps unsent edits on the device.
    pub fn to_base64(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.0)
    }

    pub fn from_base64(text: &str) -> Option<Bytes> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(text).ok().map(Bytes)
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_base64())
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Bytes::from_base64(&text).ok_or_else(|| serde::de::Error::custom("not base64"))
    }
}

/// Which text on a board is being edited together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DocOf {
    /// A page's body.
    Page(Uuid),
    /// A text file of LaTeX document `doc`.
    LatexFile { doc: Uuid, file: Uuid },
    /// A work item's description, by its number on the board.
    WorkItem(i32),
}

impl DocOf {
    /// Where its text is in its document.
    pub fn text_at(self) -> TextAt {
        match self {
            DocOf::Page(_) => TextAt::Field("body"),
            DocOf::LatexFile { file, .. } => TextAt::File(file),
            DocOf::WorkItem(_) => TextAt::Own,
        }
    }

    pub fn kind(self) -> DocKind {
        match self {
            DocOf::Page(_) => DocKind::Page,
            DocOf::LatexFile { .. } => DocKind::LatexFile,
            DocOf::WorkItem(_) => DocKind::WorkItem,
        }
    }
}

/// The kinds of text edited together (`docs.kind` on the server).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "server", derive(sqlx::Type), sqlx(type_name = "doc_kind", rename_all = "snake_case"))]
pub enum DocKind {
    Page,
    LatexFile,
    WorkItem,
}

impl DocKind {
    /// What it is, in "the page as it's saved now".
    pub fn noun(self) -> &'static str {
        match self {
            DocKind::Page => "page",
            DocKind::LatexFile => "file",
            DocKind::WorkItem => "description",
        }
    }

    /// Whether `text` is short enough to keep, or why not. The server
    /// refuses an edit that makes it longer; editors hold one back.
    pub fn fits(self, text: &str) -> Result<(), String> {
        use crate::{latex::MAX_TEXT_FILE, page::Page, work_item::WorkItemInput};
        match self {
            DocKind::Page if text.chars().count() > Page::MAX_BODY => {
                Err(format!("pages are at most {} characters", Page::MAX_BODY))
            }
            DocKind::LatexFile if text.len() > MAX_TEXT_FILE => {
                Err(format!("a file can be at most {} MB", MAX_TEXT_FILE / 1024 / 1024))
            }
            DocKind::WorkItem if text.chars().count() > WorkItemInput::MAX_DESCRIPTION => {
                Err(format!("descriptions are at most {} characters", WorkItemInput::MAX_DESCRIPTION))
            }
            _ => Ok(()),
        }
    }
}

/// A document as the server has it: everything in it, and how far
/// along its edits it is (`head`, the last edit's number).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocState {
    pub state: Bytes,
    pub head: i64,
}

/// What's come in since an editor last asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Pulled {
    /// The edits after the one it had, in order, up to `head`.
    Edits { edits: Vec<Bytes>, head: i64 },
    /// Those have been folded away (`backend::db::docs::fold`): the
    /// whole document instead, which takes in the same.
    Whole(DocState),
}

/// An edit the server has kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pushed {
    /// When what holds the text (the page, ...) was last changed, and so
    /// by whom: for a page's byline.
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_limit() {
        let item = DocOf::WorkItem(1).kind();
        assert!(item.fits(&"x".repeat(20_000)).is_ok());
        assert!(item.fits(&"x".repeat(20_001)).is_err());
        // Pages count characters; files, bytes.
        assert!(DocOf::Page(Uuid::nil()).kind().fits(&"é".repeat(100_000)).is_ok());
        let file = DocOf::LatexFile { doc: Uuid::nil(), file: Uuid::nil() }.kind();
        assert!(file.fits(&"x".repeat(crate::latex::MAX_TEXT_FILE + 1)).is_err());
    }

    /// Two editors, starting from the server's document for `text`.
    fn pair(text: &str) -> (PageDoc, PageDoc) {
        let server = PageDoc::from_text(text);
        (PageDoc::from_state(&server.state()).unwrap(), PageDoc::from_state(&server.state()).unwrap())
    }

    /// Each takes in the other's edit.
    fn swap(a: &mut PageDoc, b: &mut PageDoc, from_a: &[u8], from_b: &[u8]) {
        a.apply(from_b).unwrap();
        b.apply(from_a).unwrap();
        assert_eq!(a.text(), b.text(), "both read the same");
    }

    #[test]
    fn edits_take_the_text_where_its_asked() {
        let mut doc = PageDoc::from_text("# Plan\n\nOne\nTwo\n");
        for next in ["# Plan\n\nOne, done\nTwo\n", "Intro\n# Plan\n\nOne, done\n", "", "é ü ✓\n", "é ✓ ü\n"] {
            doc.edit_to(next).unwrap();
            assert_eq!(doc.text(), next);
        }
        assert!(doc.edit_to("é ✓ ü\n").is_none());
    }

    #[test]
    fn two_people_on_different_lines_both_land() {
        let (mut a, mut b) = pair("One\nTwo\nThree\n");
        let from_a = a.edit_to("One, by A\nTwo\nThree\n").unwrap();
        let from_b = b.edit_to("One\nTwo\nThree, by B\nFour\n").unwrap();
        swap(&mut a, &mut b, &from_a, &from_b);
        assert_eq!(a.text(), "One, by A\nTwo\nThree, by B\nFour\n");
    }

    #[test]
    fn two_people_on_the_same_line_keep_both_their_words() {
        let (mut a, mut b) = pair("The plan\n");
        let from_a = a.edit_to("The big plan\n").unwrap();
        let from_b = b.edit_to("The plan, today\n").unwrap();
        swap(&mut a, &mut b, &from_a, &from_b);
        assert_eq!(a.text(), "The big plan, today\n");
    }

    #[test]
    fn typing_into_what_someone_deleted_isnt_lost() {
        let (mut a, mut b) = pair("Keep\nOld part\nKeep\n");
        let from_a = a.edit_to("Keep\nKeep\n").unwrap();
        let from_b = b.edit_to("Keep\nOld part, still wanted\nKeep\n").unwrap();
        swap(&mut a, &mut b, &from_a, &from_b);
        assert!(a.text().contains(", still wanted"), "{:?}", a.text());
    }

    #[test]
    fn edits_can_come_twice_and_out_of_order() {
        let server = PageDoc::from_text("x\n");
        let [mut a, mut b, mut c] = [(); 3].map(|_| PageDoc::from_state(&server.state()).unwrap());
        let start = a.version();
        let first = a.edit_to("x\ny\n").unwrap();
        let second = a.edit_to("x\ny\nz\n").unwrap();
        b.apply(&second).unwrap();
        assert!(b.waiting());
        b.apply(&first).unwrap();
        b.apply(&first).unwrap();
        assert_eq!(b.text(), "x\ny\nz\n");
        assert!(!b.waiting());
        // Everything since a version, as one edit.
        c.apply(&a.since(&start)).unwrap();
        assert_eq!(c.text(), "x\ny\nz\n");
    }

    #[test]
    fn a_copy_edits_on_from_where_its_original_was() {
        let (mut a, mut b) = pair("x\n");
        let one = a.edit_to("x\na\n").unwrap();
        let mut copy = a.copy();
        let two = copy.edit_to("x\na\nb\n").unwrap();
        b.apply(&one).unwrap();
        b.apply(&two).unwrap();
        assert_eq!(b.text(), "x\na\nb\n");
    }

    #[test]
    fn a_text_in_a_space_document_is_edited_in_place() {
        use crate::space_doc::{Kind, write};
        let server = crate::space_doc::new_doc();
        let value = crate::page::PAGE.parse(serde_json::json!({ "title": "T", "body": "One\n" })).unwrap();
        write(&server, crate::page::PAGE.shape(), &value).unwrap();
        let state = server.export(ExportMode::Snapshot).unwrap();
        let mut a = PageDoc::from_state_at(&state, TextAt::Field("body")).unwrap();
        assert_eq!(a.text(), "One\n");
        let edit = a.copy().edit_to("One\nTwo\n").unwrap();
        server.import(&edit).unwrap();
        assert_eq!(crate::space_doc::read(&server)["body"], "One\nTwo\n");
        assert_eq!(crate::space_doc::read(&server)["title"], "T");
        assert!(PageDoc::from_state_at(&state, TextAt::Field("nope")).is_err());
        a.apply(&edit).unwrap();

        // A LaTeX file, by id.
        let project = crate::latex::LATEX
            .parse(serde_json::json!({ "title": "T", "main": "main.tex", "files": [
                { "id": "main", "path": "main.tex", "body": "a" }, { "id": "b", "path": "b.tex", "body": "b" }] }))
            .unwrap();
        let doc = crate::space_doc::new_doc();
        write(&doc, crate::latex::LATEX.shape(), &project).unwrap();
        let file = crate::space_doc::object_uuid("b");
        let mut b = PageDoc::from_state_at(&doc.export(ExportMode::Snapshot).unwrap(), TextAt::File(file)).unwrap();
        assert_eq!(b.text(), "b");
        doc.import(&b.edit_to("bee").unwrap()).unwrap();
        assert_eq!(crate::space_doc::read(&doc)["files"][1]["body"], "bee");
    }

    #[test]
    fn rubbish_isnt_an_edit() {
        let mut doc = PageDoc::new();
        assert!(doc.apply(b"not loro").is_err());
        assert!(PageDoc::from_state(&[0xff; 9]).is_err());
    }

    #[test]
    fn bytes_go_as_base64() {
        let json = serde_json::to_string(&Bytes(vec![1, 2, 3])).unwrap();
        assert_eq!(json, "\"AQID\"");
        assert_eq!(serde_json::from_str::<Bytes>(&json).unwrap(), Bytes(vec![1, 2, 3]));
    }
}
