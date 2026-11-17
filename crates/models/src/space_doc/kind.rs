//! Kinds of space document, and what's the same for all of them: taking
//! in an app's edit (`accept`), a whole file written (`Kind::parse`,
//! `fill_ids`).

use loro::LoroDoc;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::space::SpaceKind;

use super::{DocError, Field, Shape, check_limits, check_shape, err, read};

/// The largest edit (encoded) taken at once: a big paste, with room to
/// spare.
pub const MAX_EDIT: usize = 1024 * 1024;

/// A kind of space document: a deck, a quiz, a page, ...
pub trait Kind: Sync {
    /// Its name, as `space_docs.kind` and `item:` links have it.
    fn name(&self) -> &'static str;
    /// Its files' extension, without the dot (`sdek`).
    fn extension(&self) -> &'static str;
    /// The kinds of space it can be made in.
    fn spaces(&self) -> &'static [SpaceKind];
    /// The kind of document it belongs to, if it's made in one (a quiz, in
    /// its deck): it goes to the trash, and is deleted, with it.
    fn parent(&self) -> Option<&'static str> {
        None
    }
    /// Whether one may sit under another of its kind (a page under a
    /// page, a folder in a folder), in the same space: optional, unlike
    /// `parent`. Anything that isn't bound to a parent may also sit in a
    /// folder (`goes_under`).
    fn nests(&self) -> bool {
        false
    }
    /// Whether it's the body of a row of its own (a work item's: the row
    /// holds what's queried, the document what's written): not a file in
    /// its space, and made, trashed and deleted only with its row.
    fn record(&self) -> bool {
        false
    }
    /// How its JSON maps onto Loro.
    fn shape(&self) -> &'static Shape;
    /// How to write one, for assistants (MCP's `create_file`).
    fn guide(&self) -> &'static str {
        ""
    }
    /// A whole document as written (by an assistant, or imported), checked
    /// by the kind's own rules and put the way `read` gives it back:
    /// refused if anything is out of place, unknown or too long.
    fn parse(&self, value: Value) -> Result<Value, DocError>;
    /// The file's text, from its JSON as `read` gives it: as `parse` takes
    /// it back, keys in a readable order.
    fn render(&self, value: &Value) -> String;
    /// A file's text (`render`'s) as JSON, for `parse`.
    fn unrender(&self, text: &str) -> Result<Value, DocError> {
        serde_json::from_str(text).map_err(|e| err(format!("that isn't JSON: {e}")))
    }
    /// What it's called, from its JSON as `read` gives it: its `title`.
    fn title(&self, value: &Value) -> String {
        value["title"].as_str().unwrap_or_default().to_owned()
    }
    /// Its words, for search and embeddings.
    fn plain_text(&self, value: &Value) -> String;
    /// The ids of what's in it that people's own records point at (a
    /// deck's cards, for each person's progress), for SQL to join on.
    fn item_ids(&self, _value: &Value) -> Vec<String> {
        Vec::new()
    }
    /// The wiki titles it links to (`[[Title]]`, as `wiki::title_key`s),
    /// for "Linked from" to look up rather than read every page of the
    /// wiki.
    fn wiki_links(&self, _value: &Value) -> Vec<String> {
        Vec::new()
    }
    /// How many things it holds (cards, questions), for lists to show.
    fn size(&self, _value: &Value) -> i32 {
        0
    }
    /// What lists show beside its title (a page's icon), kept for SQL as
    /// the title is: a JSON object.
    fn summary(&self, _value: &Value) -> Value {
        Value::Object(serde_json::Map::new())
    }
}

/// `Kind::parse` for a kind whose file is `T`: read as `T` (which should
/// refuse unknown keys), checked, and back to JSON, which settles how
/// every value is written (a whole number as `2.0` where a number may be
/// a fraction), so `write` sees no change where there's none. `check` may
/// put it right first (trim it, fill in what's missing): what it checked
/// is what's saved.
pub fn parse_as<T: Serialize + DeserializeOwned>(
    value: Value,
    check: impl FnOnce(&mut T) -> Result<(), DocError>,
) -> Result<Value, DocError> {
    let mut typed: T = serde_json::from_value(value).map_err(|e| err(e.to_string()))?;
    check(&mut typed)?;
    serde_json::to_value(&typed).map_err(|e| err(e.to_string()))
}

/// For `Kind::plain_text`: the texts that aren't empty, a blank line
/// between each.
pub fn join_texts<T: AsRef<str>>(texts: impl IntoIterator<Item = T>) -> String {
    let mut out = String::new();
    for text in texts {
        let text = text.as_ref();
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(text);
    }
    out
}

/// For `Kind::size`: how many items `value`'s list `key` holds (none if it
/// isn't a list).
pub fn list_len(value: &Value, key: &str) -> i32 {
    value[key].as_array().map_or(0, |list| i32::try_from(list.len()).unwrap_or(i32::MAX))
}

/// `Kind::render` for a kind whose file is `T`: its fields in order, as
/// pretty JSON. Falls back to the JSON as it is if it doesn't read as `T`
/// (a document an older kind wrote).
pub fn render_as<T: Serialize + DeserializeOwned>(value: &Value) -> String {
    let pretty = match <T as Deserialize>::deserialize(value) {
        Ok(typed) => serde_json::to_string_pretty(&typed),
        Err(_) => serde_json::to_string_pretty(value),
    };
    pretty.unwrap_or_default()
}

/// A file's name in a folder: its title (a `/` in it made `-`) and
/// extension (none if it's empty: a folder's), with ` (2)`, ` (3)`, ...
/// after the title if `taken` already has it. Adds it to `taken`.
pub fn file_name(title: &str, extension: &str, taken: &mut std::collections::HashSet<String>) -> String {
    let title = match title.trim() {
        "" => "Untitled".to_owned(),
        title => title.replace('/', "-"),
    };
    let dot = if extension.is_empty() { "" } else { "." };
    let mut name = format!("{title}{dot}{extension}");
    let mut n = 1;
    while taken.contains(&name.to_lowercase()) {
        n += 1;
        name = format!("{title} ({n}){dot}{extension}");
    }
    taken.insert(name.to_lowercase());
    name
}

/// A new id for something in a document: eight characters, a-z and 2-7
/// (no 0/O or 1/l to mix up), random, so devices offline make them
/// without asking anyone. One in a trillion or so per pair.
pub fn new_id() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let bytes = Uuid::new_v4().into_bytes();
    bytes[..8].iter().map(|byte| LETTERS[usize::from(byte % 32)] as char).collect()
}

/// The uuid an object written with id `id` gets, in kinds whose objects
/// have uuids (diagrams' shapes, slides): the id itself if it is one, or
/// else the same one for the same name every time, so an assistant can
/// name shapes `"api"` and write the file again.
pub fn object_uuid(id: &str) -> Uuid {
    /// Names' namespace (any fixed uuid).
    const NAMES: Uuid = Uuid::from_u128(0x5348_4f55_5345_4f42_4a45_4354_4e41_4d45);
    Uuid::parse_str(id).unwrap_or_else(|_| Uuid::new_v5(&NAMES, id.as_bytes()))
}

/// `object_uuid` as text, for an object written with `id`: from its own id
/// if it has one, or else from `fallback` (its place, say), so one written
/// without an id gets the same one each time its file is written.
pub fn stable_id(id: &str, fallback: impl FnOnce() -> String) -> String {
    match id.trim() {
        "" => object_uuid(fallback().trim()).to_string(),
        id => object_uuid(id).to_string(),
    }
}

/// Gives every list item that has no id one (`new_id`): an assistant
/// adding a card needn't make one up.
pub fn fill_ids(shape: &Shape, value: &mut Value) {
    let Value::Object(object) = value else { return };
    for (key, field) in shape.fields {
        match (field, object.get_mut(*key)) {
            (Field::Object(inner), Some(value)) => fill_ids(inner, value),
            (Field::List { id, item, .. }, Some(Value::Array(items))) => {
                for value in items {
                    if let Value::Object(object) = value
                        && !object.get(*id).is_some_and(Value::is_string)
                    {
                        object.insert((*id).to_owned(), Value::String(new_id()));
                    }
                    fill_ids(item, value);
                }
            }
            _ => {}
        }
    }
}

/// Takes in an edit sent as raw Loro (by an app, a browser) if it keeps
/// the document sound: built the way the kind's shape says, and within
/// its limits. Limits are judged against what the sender had, not the
/// merged result: two edits each fine on their own can merge to a text
/// that's too long, and both are kept (the app shows it over). So when
/// the merged document is over, the edit is tried again on its sender's
/// version (`check_limits`).
///
/// On an error the document has the edit in it: throw it away.
pub fn accept(doc: &LoroDoc, kind: &dyn Kind, edit: &[u8]) -> Result<(), DocError> {
    if edit.len() > MAX_EDIT {
        return Err(err("that edit is too big"));
    }
    let shape = kind.shape();
    let before = read(doc);
    let status = doc.import(edit).map_err(|_| err("that isn't an edit of this document"))?;
    if status.pending.is_some() {
        return Err(err("that edit builds on edits the server hasn't got"));
    }
    check_shape(doc, shape)?;
    if check_limits(shape, Some(&before), &read(doc)).is_ok() {
        return Ok(());
    }
    let meta = LoroDoc::decode_import_blob_meta(edit, false).map_err(|_| err("that isn't an edit of this document"))?;
    let theirs = doc.fork_at(&meta.start_frontiers)?;
    let had = read(&theirs);
    theirs.import(edit).map_err(|_| err("that isn't an edit of this document"))?;
    check_limits(shape, Some(&had), &read(&theirs))
}

impl std::fmt::Debug for dyn Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
