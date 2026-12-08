//! Keeping a board's space documents on a device (docs/plans/document-store.md,
//! "Sync" and "Offline"): what an app asks for (`Known`), what it gets
//! (`BoardDocs`), and what it sends (`PushDoc`: edits, moves and the
//! trash), several documents at once, new ones too, in one transaction.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{collab::Bytes, space_doc::DocState};

/// About the most bytes of documents' contents in one answer (the first
/// document comes whatever its size); an app asks again for the rest.
/// Base64 on the wire makes it a third more.
pub const PULL_BYTES: i64 = 2 * 1024 * 1024;
/// Most documents in one push.
pub const MAX_PUSH: usize = 50;
/// Most documents opened at once (`OpenedDocs`).
pub const MAX_OPEN: usize = 50;

/// Most boards asked about at once (`api::sync::board_marks`).
pub const MAX_MARKS: usize = 500;

/// Where a board's documents stand, to tell whether it changed since a
/// device last pulled it without pulling it (`api::sync::board_marks`):
/// how many times its list has changed, and the sum of its documents' edit
/// numbers, which any edit moves. Equal marks, nothing to pull.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardMark {
    pub list: i64,
    pub edits: i64,
}

/// Documents opened on a device that it doesn't have yet
/// (`api::sync::open_docs`): each one's `DocMeta` and contents, of those
/// the reader may see, and nothing else of the board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenedDocs {
    pub docs: Vec<DocMeta>,
    pub states: Vec<(Uuid, DocState)>,
}

/// What a list shows of a document, and where it is: kept beside its
/// contents, which an app may not have yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocMeta {
    pub id: Uuid,
    pub space: Uuid,
    pub parent: Option<Uuid>,
    /// Its `Kind::name`.
    pub kind: String,
    pub title: String,
    /// `Kind::summary`: a page's icon, a deck's counts.
    pub summary: Value,
    pub size: i32,
    pub position: i32,
    /// In the trash since then (with what it's in, maybe).
    pub trashed_at: Option<DateTime<Utc>>,
    /// The edit it's at on the server.
    pub head: i64,
    pub updated_at: DateTime<Utc>,
    /// Who made it, and who last changed it (`None` once they've gone, or
    /// in copies kept before these were).
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(default)]
    pub updated_by: Option<Uuid>,
    /// Who put it in the trash, while it's there.
    #[serde(default)]
    pub trashed_by: Option<Uuid>,
    /// Whether anyone but `created_by` has changed it. Its maker may trash
    /// one nobody else has, without `Permission::Delete`. In lists kept
    /// before this was, it counts as changed.
    #[serde(default = "edited_by_others")]
    pub others_edited: bool,
    /// A work item's number (`#12`), which its address uses: so a link to
    /// it can go there from what's on the device. `None` for anything else,
    /// and in lists kept before this was.
    #[serde(default)]
    pub number: Option<i32>,
}

/// `DocMeta::others_edited` in lists kept before it was.
fn edited_by_others() -> bool {
    true
}

/// A document an app has, up to edit `head`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub id: Uuid,
    pub head: i64,
}

/// A board's documents an app may see: every one's `DocMeta`, and the
/// contents of those it asked for that it's behind on (open ones first,
/// about `PULL_BYTES` at most; `more` if there are others).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardDocs {
    pub docs: Vec<DocMeta>,
    pub states: Vec<(Uuid, DocState)>,
    pub more: bool,
}

/// A document made on a device: where it goes, and of what kind. Its
/// contents are the push's edit, from an empty document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewDoc {
    pub space: Uuid,
    pub parent: Option<Uuid>,
    pub kind: String,
}

/// Where a document goes: into `space` (another space on the board that
/// takes it and what's under it, which go along; `None` stays in its own),
/// under `parent` there (a folder, or for kinds that nest, one of its kind;
/// `None` for the top), just before `before` there, or last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocPlace {
    /// Missing from what apps from before sent, and kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Uuid>,
    pub parent: Option<Uuid>,
    pub before: Option<Uuid>,
}

/// One document's changes from a device: its edits (all of them, for a
/// `new` one; empty if only its place or the trash changed), where it was
/// moved, and whether it went in the trash (`true`) or came out (`false`).
/// The server takes them in that order, but a restore first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PushDoc {
    pub id: Uuid,
    pub new: Option<NewDoc>,
    pub edit: Bytes,
    #[serde(default)]
    pub place: Option<DocPlace>,
    #[serde(default)]
    pub trash: Option<bool>,
}

/// What became of one `PushDoc`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Pushed {
    /// Kept (or already had): the document is at edit `head`.
    Kept { head: i64 },
    /// Its edits kept (it's at edit `head`), but not its move, trash or
    /// restore, for this reason: it stays where the server has it.
    Unmoved { head: i64, why: String },
    /// No such document, or it (or its space) is in the trash; for a new
    /// one, its space or parent is.
    Gone,
    /// Not taken, for this reason: the app starts that document over from
    /// the server's.
    Refused(String),
}
