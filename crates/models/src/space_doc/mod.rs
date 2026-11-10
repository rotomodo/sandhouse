//! Space documents: what a space holds (a deck, a page, a diagram, ...),
//! each a Loro document everyone edits together, and each readable and
//! writable as JSON. See `docs/plans/document-store.md`.
//!
//! A kind of document says how its JSON maps onto Loro with a `Shape`:
//! which keys are live text (merged character by character), which are
//! objects of their own (merged key by key), and which are lists of
//! objects matched by an id (moved, added and removed one by one). Every
//! other key is a plain value: the last write wins. The rest is the same
//! for every kind:
//!
//! - `read`: the document as JSON.
//! - `write`: a whole new JSON made into the smallest edits, so it merges
//!   with everyone else's. `write_at` does it from the version the writer
//!   read, so it can't undo what others changed since.
//! - `check_value`, `check_shape`, `check_limits`: what a write or an
//!   edit must pass before it's kept.
//!
//! The same code runs in the browser, the apps and the server.

use std::collections::{HashMap, HashSet};
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use loro::{
    Container, ExportMode, Frontiers, LoroDoc, LoroError, LoroMap, LoroMovableList, LoroText, LoroValue, ToJson,
    UpdateOptions, ValueOrContainer,
};
use serde_json::{Map, Value};

#[cfg(test)]
mod tests;

mod action;
mod kind;
pub use action::{DocAction, Version, VersionView};
pub use kind::{Kind, MAX_EDIT, accept, file_name, fill_ids, new_id, object_uuid, parse_as, render_as};

/// Every kind of space document.
static KINDS: &[&dyn Kind] = &[
    &crate::study::DECK,
    &crate::study::QUIZ,
    &crate::diagram::DIAGRAM,
    &crate::slides::PRESENTATION,
    &crate::page::PAGE,
    &crate::latex::LATEX,
    &crate::work_item::WORK_ITEM,
    &crate::folder::FOLDER,
];

/// Every kind of space document.
pub fn kinds() -> &'static [&'static dyn Kind] {
    KINDS
}

/// The kind named `name` (`Kind::name`).
pub fn kind(name: &str) -> Option<&'static dyn Kind> {
    KINDS.iter().copied().find(|kind| kind.name() == name)
}

/// Whether a document of kind `child` may sit under one of kind `parent`
/// in the same space, by being moved there: in a folder, anything that's
/// a file of its own and not bound to a parent (a quiz, to its deck); and
/// under one of its own kind, a kind that `nests` (a page under a page).
pub fn goes_under(child: &dyn Kind, parent: &dyn Kind) -> bool {
    if child.parent().is_some() || child.record() {
        return false;
    }
    parent.name() == crate::folder::FOLDER.name() || (child.nests() && child.name() == parent.name())
}

/// A JSON object.
type Object = Map<String, Value>;

/// The document's root map: everything a kind holds is under it.
pub const ROOT: &str = "root";

/// Texts longer than this (in bytes) are diffed line by line, which is
/// fast on any size; shorter ones character by character.
const LINE_DIFF_OVER: usize = 50_000;

/// How long a character diff may take before it's done by lines instead.
const DIFF_TIMEOUT_MS: f64 = 50.0;

/// How a key that isn't a plain value maps onto Loro.
#[derive(Clone, Copy, Debug)]
pub enum Field {
    /// Live text: concurrent edits merge character by character. At most
    /// `max` characters (see `check_limits`).
    Text { max: usize },
    /// An object of its own, merged key by key.
    Object(&'static Shape),
    /// Objects matched by their `id` key, each moved, added, removed and
    /// changed on its own. At most `max` of them.
    List { id: &'static str, max: usize, item: &'static Shape },
}

/// An object's keys that aren't plain values. Keys not listed are plain
/// values (strings, numbers, flags, or whole JSON values): the last write
/// wins.
#[derive(Debug)]
pub struct Shape {
    pub fields: &'static [(&'static str, Field)],
}

impl Shape {
    fn field(&self, key: &str) -> Option<Field> {
        self.fields.iter().find(|(name, _)| *name == key).map(|(_, field)| *field)
    }
}

/// Why a document, a write or an edit was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocError(pub String);

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DocError {}

impl From<LoroError> for DocError {
    fn from(err: LoroError) -> Self {
        DocError(err.to_string())
    }
}

pub fn err(message: impl Into<String>) -> DocError {
    DocError(message.into())
}

/// A new, empty document, with a random peer id of its own. Each tab,
/// device and server write gets its own: two writers sharing one corrupt
/// the document.
pub fn new_doc() -> LoroDoc {
    let doc = LoroDoc::new();
    // Each change keeps when it was made, for going back to a version.
    doc.set_record_timestamp(true);
    doc
}

/// A document from its saved bytes (a snapshot, or edits).
pub fn load(bytes: &[u8]) -> Result<LoroDoc, DocError> {
    let doc = new_doc();
    doc.import(bytes)?;
    Ok(doc)
}

/// The document as JSON: live text as strings, lists as arrays.
pub fn read(doc: &LoroDoc) -> Value {
    doc.get_map(ROOT).get_deep_value().to_json_value()
}

/// The version the document is at, as a string to hand a writer and get
/// back with their write (`write_at`).
pub fn version(doc: &LoroDoc) -> String {
    URL_SAFE_NO_PAD.encode(doc.oplog_frontiers().encode())
}

/// A version `version` gave.
pub fn parse_version(version: &str) -> Result<Frontiers, DocError> {
    let bytes = URL_SAFE_NO_PAD.decode(version).map_err(|_| err("that isn't a version of this document"))?;
    Frontiers::decode(&bytes).map_err(|_| err("that isn't a version of this document"))
}

/// Makes `value` the document's content, as the smallest edits that get
/// there, and commits them. Run `check_value` and `check_shape` first: a
/// write that fails partway leaves edits half made, and the document
/// should then be thrown away.
pub fn write(doc: &LoroDoc, shape: &Shape, value: &Value) -> Result<(), DocError> {
    let Value::Object(object) = value else { return Err(err("a document is a JSON object")) };
    write_map(&doc.get_map(ROOT), shape, object)?;
    doc.commit();
    Ok(())
}

/// `write`, as if made at `base`: the version the writer read. What others
/// changed since stays (a text edited since keeps its edit unless the
/// writer changed it too, and then both merge), as two offline devices'
/// edits do.
pub fn write_at(doc: &LoroDoc, base: &Frontiers, shape: &Shape, value: &Value) -> Result<(), DocError> {
    if *base == doc.oplog_frontiers() {
        return write(doc, shape, value);
    }
    let fork = doc.fork_at(base).map_err(|_| err("that isn't a version of this document"))?;
    let from = fork.oplog_vv();
    write(&fork, shape, value)?;
    let edits = fork.export(ExportMode::updates(&from)).map_err(|e| err(e.to_string()))?;
    doc.import(&edits)?;
    Ok(())
}

fn write_map(map: &LoroMap, shape: &Shape, object: &Object) -> Result<(), DocError> {
    let gone: Vec<String> = map.keys().map(|key| key.to_string()).filter(|key| !object.contains_key(key)).collect();
    for key in gone {
        map.delete(&key)?;
    }
    for (key, value) in object {
        match (shape.field(key), value) {
            (Some(_), Value::Null) => {
                if map.get(key).is_some() {
                    map.delete(key)?;
                }
            }
            (Some(Field::Text { .. }), Value::String(text)) => set_text(&map.ensure_mergeable_text(key)?, text)?,
            (Some(Field::Object(inner)), Value::Object(object)) => {
                write_map(&map.ensure_mergeable_map(key)?, inner, object)?
            }
            (Some(Field::List { id, item, .. }), Value::Array(items)) => {
                write_list(&map.ensure_mergeable_movable_list(key)?, id, item, items)?
            }
            (Some(_), _) => return Err(err(format!("`{key}` isn't the right type"))),
            (None, value) => {
                let new = to_loro(value);
                let same = matches!(map.get(key), Some(ValueOrContainer::Value(old)) if old == new);
                if !same {
                    map.insert(key, new)?;
                }
            }
        }
    }
    Ok(())
}

fn set_text(text: &LoroText, new: &str) -> Result<(), DocError> {
    if text.to_string() == new {
        return Ok(());
    }
    let by_chars = new.len() <= LINE_DIFF_OVER
        && text.update(new, UpdateOptions { timeout_ms: Some(DIFF_TIMEOUT_MS), ..UpdateOptions::default() }).is_ok();
    if !by_chars {
        text.update_by_line(new, UpdateOptions::default()).map_err(|_| err("couldn't work out what changed"))?;
    }
    Ok(())
}

/// The id of a list's item `index`, if it's an object with one.
fn item_id(list: &LoroMovableList, index: usize, id: &str) -> Option<String> {
    match list.get(index)? {
        ValueOrContainer::Container(Container::Map(map)) => match map.get(id)? {
            ValueOrContainer::Value(LoroValue::String(value)) => Some(value.to_string()),
            _ => None,
        },
        _ => None,
    }
}

fn write_list(list: &LoroMovableList, id: &str, shape: &Shape, items: &[Value]) -> Result<(), DocError> {
    let wanted = list_ids(id, items)?;
    let keep: HashSet<&str> = wanted.iter().map(|(key, _)| *key).collect();
    let mut have: Vec<Option<String>> = (0..list.len()).map(|index| item_id(list, index, id)).collect();
    // What's gone, from the end so the indexes hold.
    for index in (0..have.len()).rev() {
        if !have[index].as_deref().is_some_and(|key| keep.contains(key)) {
            list.delete(index, 1)?;
            have.remove(index);
        }
    }
    // Then each in its place: everything before `index` is already.
    for (index, (key, object)) in wanted.iter().enumerate() {
        match have.iter().position(|had| had.as_deref() == Some(*key)) {
            Some(at) if at == index => {}
            Some(at) => {
                list.mov(at, index)?;
                let moved = have.remove(at);
                have.insert(index, moved);
            }
            None => {
                list.insert_container(index, LoroMap::new())?;
                have.insert(index, Some((*key).to_owned()));
            }
        }
        let Some(ValueOrContainer::Container(Container::Map(map))) = list.get(index) else {
            return Err(err("a list's item isn't an object"));
        };
        write_map(&map, shape, object)?;
    }
    // Two with one id (made apart, merged): the later ones go.
    while list.len() > wanted.len() {
        list.delete(wanted.len(), 1)?;
    }
    Ok(())
}

/// A list's items with their ids, refusing one without an id or two with
/// the same.
fn list_ids<'a>(id: &str, items: &'a [Value]) -> Result<Vec<(&'a str, &'a Object)>, DocError> {
    let mut seen = HashSet::new();
    items
        .iter()
        .map(|item| {
            let object = item.as_object().ok_or_else(|| err("a list's items are objects"))?;
            let key =
                object.get(id).and_then(Value::as_str).ok_or_else(|| err(format!("every item needs an `{id}`")))?;
            if !seen.insert(key) {
                return Err(err(format!("two items have the {id} `{key}`")));
            }
            Ok((key, object))
        })
        .collect()
}

fn to_loro(value: &Value) -> LoroValue {
    match value {
        Value::Null => LoroValue::Null,
        Value::Bool(flag) => LoroValue::from(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(int) => LoroValue::from(int),
            None => LoroValue::from(number.as_f64().unwrap_or(0.0)),
        },
        Value::String(text) => LoroValue::from(text.as_str()),
        Value::Array(items) => LoroValue::from(items.iter().map(to_loro).collect::<Vec<_>>()),
        Value::Object(object) => LoroValue::from(
            object.iter().map(|(key, value)| (key.clone(), to_loro(value))).collect::<HashMap<String, LoroValue>>(),
        ),
    }
}

/// Checks a JSON value fits `shape` before it's written: objects, text and
/// lists where the shape has them, and every list item with an id of its
/// own. A kind's own type checks the plain values.
pub fn check_value(shape: &Shape, value: &Value) -> Result<(), DocError> {
    let Value::Object(object) = value else { return Err(err("a document is a JSON object")) };
    check_value_map(shape, object, "")
}

fn check_value_map(shape: &Shape, object: &Object, path: &str) -> Result<(), DocError> {
    for (key, field) in shape.fields {
        let at = format!("{path}{key}");
        match (field, object.get(*key)) {
            (_, None | Some(Value::Null)) => {}
            (Field::Text { .. }, Some(Value::String(_))) => {}
            (Field::Object(inner), Some(Value::Object(object))) => check_value_map(inner, object, &format!("{at}."))?,
            (Field::List { id, item, .. }, Some(Value::Array(items))) => {
                for (key, object) in list_ids(id, items).map_err(|e| err(format!("`{at}`: {e}")))? {
                    check_value_map(item, object, &format!("{at}[{key}]."))?;
                }
            }
            _ => return Err(err(format!("`{at}` isn't the right type"))),
        }
    }
    Ok(())
}

/// Checks the document is built the way `shape` says: live text, objects
/// and lists where it has them, plain values everywhere else. An edit sent
/// as raw Loro could put anything anywhere; this is what's checked before
/// one is kept.
pub fn check_shape(doc: &LoroDoc, shape: &Shape) -> Result<(), DocError> {
    check_shape_map(&doc.get_map(ROOT), shape, "")
}

fn check_shape_map(map: &LoroMap, shape: &Shape, path: &str) -> Result<(), DocError> {
    for key in map.keys() {
        let key = key.to_string();
        let Some(value) = map.get(&key) else { continue };
        let at = format!("{path}{key}");
        match (shape.field(&key), value) {
            (Some(_), ValueOrContainer::Value(LoroValue::Null)) => {}
            (Some(Field::Text { .. }), ValueOrContainer::Container(Container::Text(_))) => {}
            (Some(Field::Object(inner)), ValueOrContainer::Container(Container::Map(map))) => {
                check_shape_map(&map, inner, &format!("{at}."))?
            }
            (Some(Field::List { id, item, .. }), ValueOrContainer::Container(Container::MovableList(list))) => {
                for index in 0..list.len() {
                    let Some(ValueOrContainer::Container(Container::Map(map))) = list.get(index) else {
                        return Err(err(format!("`{at}` holds something that isn't an object")));
                    };
                    let key = item_id(&list, index, id).ok_or_else(|| err(format!("an item in `{at}` has no {id}")))?;
                    check_shape_map(&map, item, &format!("{at}[{key}]."))?;
                }
            }
            (None, ValueOrContainer::Value(_)) => {}
            _ => return Err(err(format!("`{at}` isn't the right type"))),
        }
    }
    Ok(())
}

/// Checks texts and lists are within their limits, as `after <=
/// max(before, limit)`: nothing may go over a limit, or grow once it's
/// over (two edits each fine on its own can merge to too long), but
/// shrinking one that's over is always fine. `before` is the document as
/// the writer had it (`None` for a new one); items are matched by id.
pub fn check_limits(shape: &Shape, before: Option<&Value>, after: &Value) -> Result<(), DocError> {
    let Value::Object(after) = after else { return Err(err("a document is a JSON object")) };
    check_limits_map(shape, before.and_then(Value::as_object), after, "")
}

fn check_limits_map(shape: &Shape, before: Option<&Object>, after: &Object, path: &str) -> Result<(), DocError> {
    for (key, field) in shape.fields {
        let at = format!("{path}{key}");
        let was = before.and_then(|before| before.get(*key));
        match (field, after.get(*key)) {
            (Field::Text { max }, Some(Value::String(text))) => {
                let now = text.chars().count();
                let had = was.and_then(Value::as_str).map_or(0, |text| text.chars().count());
                if now > *max && now > had {
                    return Err(err(format!("`{at}` is longer than {max} characters")));
                }
            }
            (Field::Object(inner), Some(Value::Object(object))) => {
                check_limits_map(inner, was.and_then(Value::as_object), object, &format!("{at}."))?
            }
            (Field::List { id, max, item }, Some(Value::Array(items))) => {
                let had: HashMap<&str, &Object> = was
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| {
                        let object = item.as_object()?;
                        Some((object.get(*id)?.as_str()?, object))
                    })
                    .collect();
                if items.len() > *max && items.len() > had.len() {
                    return Err(err(format!("`{at}` holds more than {max}")));
                }
                for object in items.iter().filter_map(Value::as_object) {
                    let key = object.get(*id).and_then(Value::as_str).unwrap_or_default();
                    check_limits_map(item, had.get(key).copied(), object, &format!("{at}[{key}]."))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A document as an app opens it or catches up: edits after the app's
/// `since`, or, when it has nothing yet (or those edits have been folded
/// away), a snapshot and the edits after that. Either way it's then at
/// edit `head`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocState {
    pub snapshot: Option<crate::collab::Bytes>,
    pub edits: Vec<crate::collab::Bytes>,
    pub head: i64,
}

/// A `DocState` with a snapshot, as one state: the snapshot with the
/// edits after it taken in (for editors that take a single state).
pub fn whole(state: &DocState) -> Result<Vec<u8>, DocError> {
    let snapshot = state.snapshot.as_ref().map(|bytes| bytes.0.as_slice()).unwrap_or_default();
    let doc = load(snapshot)?;
    for edit in &state.edits {
        doc.import(&edit.0)?;
    }
    doc.export(ExportMode::Snapshot).map_err(|e| err(e.to_string()))
}
